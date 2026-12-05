//! The MaxMind DB data section decoder, the PHP twin's `MaxMind\Decoder` step for step, with a
//! bound on nesting and on the values one decode may produce, so a corrupt file can't recurse
//! or allocate without end.

use std::collections::HashMap;

use crate::GeolocationError;
use crate::php;

use super::Value;

const TYPE_EXTENDED: usize = 0;
const TYPE_POINTER: usize = 1;
const TYPE_UTF8_STRING: usize = 2;
const TYPE_DOUBLE: usize = 3;
const TYPE_BYTES: usize = 4;
const TYPE_UINT16: usize = 5;
const TYPE_UINT32: usize = 6;
const TYPE_MAP: usize = 7;
const TYPE_INT32: usize = 8;
const TYPE_UINT64: usize = 9;
const TYPE_UINT128: usize = 10;
const TYPE_ARRAY: usize = 11;
const TYPE_BOOLEAN: usize = 14;
const TYPE_FLOAT: usize = 15;

/// The deepest nesting (maps, arrays and pointers) one value may have.
const MAX_DEPTH: usize = 64;

/// The most values one decode may produce.
const MAX_VALUES: usize = 100_000;

pub(crate) struct Decoder<'a> {
    buffer: &'a [u8],
    pointer_base: usize,
    values: usize,
}

impl<'a> Decoder<'a> {
    pub(crate) fn new(buffer: &'a [u8], pointer_base: usize) -> Self {
        Self {
            buffer,
            pointer_base,
            values: 0,
        }
    }

    /// The value at `offset`, and the offset after it.
    pub(crate) fn decode(&mut self, offset: usize) -> Result<(Value, usize), GeolocationError> {
        self.decode_at(offset, 0)
    }

    fn decode_at(&mut self, offset: usize, depth: usize) -> Result<(Value, usize), GeolocationError> {
        if depth > MAX_DEPTH {
            return Err(GeolocationError::corrupt("data is nested too deeply"));
        }
        self.values += 1;
        if self.values > MAX_VALUES {
            return Err(GeolocationError::corrupt("a record holds too many values"));
        }
        let control = self.byte_at(offset)?;
        let mut offset = offset + 1;
        let mut kind = usize::from(control >> 5);
        if kind == TYPE_EXTENDED {
            kind = usize::from(self.byte_at(offset)?) + 7;
            offset += 1;
        }
        if kind == TYPE_POINTER {
            return self.decode_pointer(control, offset, depth);
        }
        let (size, offset) = self.size_from_control(control, offset)?;
        self.decode_by_type(kind, size, offset, depth)
    }

    fn decode_by_type(
        &mut self,
        kind: usize,
        size: usize,
        offset: usize,
        depth: usize,
    ) -> Result<(Value, usize), GeolocationError> {
        let end = offset.checked_add(size).ok_or_else(GeolocationError::truncated);
        match kind {
            TYPE_MAP => self.decode_map(size, offset, depth),
            TYPE_ARRAY => self.decode_array(size, offset, depth),
            TYPE_UTF8_STRING => {
                let bytes = self.bytes(offset, size)?;
                let value = match String::from_utf8(bytes.to_vec()) {
                    Ok(text) => Value::String(text),
                    Err(error) => Value::Bytes(error.into_bytes()),
                };
                Ok((value, end?))
            }
            TYPE_BYTES => Ok((Value::Bytes(self.bytes(offset, size)?.to_vec()), end?)),
            TYPE_UINT16 | TYPE_UINT32 | TYPE_UINT64 | TYPE_UINT128 => Ok((self.decode_unsigned(offset, size)?, end?)),
            TYPE_INT32 => Ok((Value::Int(self.decode_int32(offset, size)?), end?)),
            TYPE_DOUBLE => {
                if size != 8 {
                    return Err(GeolocationError::corrupt(format!("double of size [{size}]")));
                }
                let mut raw = [0_u8; 8];
                raw.copy_from_slice(self.bytes(offset, 8)?);
                Ok((Value::Double(f64::from_be_bytes(raw)), end?))
            }
            TYPE_FLOAT => {
                if size != 4 {
                    return Err(GeolocationError::corrupt(format!("float of size [{size}]")));
                }
                let mut raw = [0_u8; 4];
                raw.copy_from_slice(self.bytes(offset, 4)?);
                Ok((Value::Float(f32::from_be_bytes(raw)), end?))
            }
            TYPE_BOOLEAN => Ok((Value::Boolean(size != 0), offset)),
            _ => Err(GeolocationError::corrupt(format!("unknown data type [{kind}]"))),
        }
    }

    fn decode_map(&mut self, size: usize, mut offset: usize, depth: usize) -> Result<(Value, usize), GeolocationError> {
        let mut map: Vec<(String, Value)> = Vec::new();
        // Each key's position, so a corrupt map of ~50,000 keys stays linear.
        let mut positions: HashMap<String, usize> = HashMap::new();
        for _ in 0..size {
            let (key, next) = self.decode_at(offset, depth + 1)?;
            let (value, next) = self.decode_at(next, depth + 1)?;
            offset = next;
            let key = key
                .to_php_string()
                .ok_or_else(|| GeolocationError::corrupt("a map key is not a string"))?;
            // A repeated key keeps its first position and takes the later value, as a PHP array.
            if let Some(entry) = positions.get(&key).and_then(|position| map.get_mut(*position)) {
                entry.1 = value;
            } else {
                positions.insert(key.clone(), map.len());
                map.push((key, value));
            }
        }
        Ok((Value::Map(map), offset))
    }

    fn decode_array(
        &mut self,
        size: usize,
        mut offset: usize,
        depth: usize,
    ) -> Result<(Value, usize), GeolocationError> {
        let mut items = Vec::new();
        for _ in 0..size {
            let (value, next) = self.decode_at(offset, depth + 1)?;
            items.push(value);
            offset = next;
        }
        Ok((Value::Array(items), offset))
    }

    fn decode_pointer(&mut self, control: u8, offset: usize, depth: usize) -> Result<(Value, usize), GeolocationError> {
        let size = usize::from((control >> 3) & 0x03);
        let value = usize::from(control & 0x07);
        // The spec joins the value bits with the following bytes first and only then adds the
        // size's base.
        let pointer = match size {
            0 => (value << 8) | usize::from(self.byte_at(offset)?),
            1 => ((value << 16) | self.uint(offset, 2)?) + 2048,
            2 => ((value << 24) | self.uint(offset, 3)?) + 526_336,
            _ => self.uint(offset, 4)?,
        };
        let target = self
            .pointer_base
            .checked_add(pointer)
            .ok_or_else(GeolocationError::truncated)?;
        let (decoded, _) = self.decode_at(target, depth + 1)?;
        Ok((decoded, offset + size + 1))
    }

    fn size_from_control(&self, control: u8, offset: usize) -> Result<(usize, usize), GeolocationError> {
        let size = usize::from(control & 0x1F);
        Ok(match size {
            0..29 => (size, offset),
            29 => (29 + usize::from(self.byte_at(offset)?), offset + 1),
            30 => (285 + self.uint(offset, 2)?, offset + 2),
            _ => (65_821 + self.uint(offset, 3)?, offset + 3),
        })
    }

    /// PHP keeps an unsigned value that fits a signed 64-bit integer as an integer, and anything
    /// wider as a `0x…` hex string, so no precision is lost.
    fn decode_unsigned(&self, offset: usize, size: usize) -> Result<Value, GeolocationError> {
        if size == 0 {
            return Ok(Value::Uint(0));
        }
        let bytes = self.bytes(offset, size)?;
        if size <= 7 {
            return Ok(Value::Uint(
                bytes.iter().fold(0, |value, byte| (value << 8) | u64::from(*byte)),
            ));
        }
        let hex = hex::encode(bytes);
        let trimmed = hex.trim_start_matches('0');
        if trimmed.is_empty() {
            return Ok(Value::Uint(0));
        }
        if size == 8 && (trimmed.len() < 16 || trimmed.as_bytes()[0] < b'8') {
            return Ok(Value::Uint(u64::from_str_radix(trimmed, 16).unwrap_or(0)));
        }
        Ok(Value::BigUint(format!("0x{trimmed}")))
    }

    /// PHP's 64-bit arithmetic, wrapping as it does for a corrupt size over four bytes.
    fn decode_int32(&self, offset: usize, size: usize) -> Result<i64, GeolocationError> {
        if size == 0 {
            return Ok(0);
        }
        let value = self
            .bytes(offset, size)?
            .iter()
            .fold(0_i64, |value, byte| value.wrapping_shl(8) | i64::from(*byte));
        let bits = size * 8;
        let shift = |amount: usize| {
            u32::try_from(amount)
                .ok()
                .filter(|amount| *amount < 64)
                .map_or(0, |amount| 1_i64 << amount)
        };
        let sign_bit = shift(bits - 1);
        if value & sign_bit != 0 {
            return Ok(value.wrapping_sub(shift(bits)));
        }
        Ok(value)
    }

    fn uint(&self, offset: usize, size: usize) -> Result<usize, GeolocationError> {
        let mut value = 0_usize;
        for index in 0..size {
            value = (value << 8) | usize::from(self.byte_at(offset + index)?);
        }
        Ok(value)
    }

    fn byte_at(&self, offset: usize) -> Result<u8, GeolocationError> {
        self.buffer.get(offset).copied().ok_or_else(GeolocationError::truncated)
    }

    fn bytes(&self, offset: usize, size: usize) -> Result<&'a [u8], GeolocationError> {
        if size == 0 {
            return Ok(&[]);
        }
        offset
            .checked_add(size)
            .and_then(|end| self.buffer.get(offset..end))
            .ok_or_else(GeolocationError::truncated)
    }
}

impl Value {
    /// `(string) $value` as PHP casts a map key; `None` for a map or an array.
    pub(crate) fn to_php_string(&self) -> Option<String> {
        Some(match self {
            Self::String(text) => text.clone(),
            Self::Bytes(bytes) => String::from_utf8_lossy(bytes).into_owned(),
            Self::Uint(value) => value.to_string(),
            Self::BigUint(hex) => hex.clone(),
            Self::Int(value) => value.to_string(),
            Self::Double(value) => php::float_to_string(*value),
            Self::Float(value) => php::float_to_string(f64::from(*value)),
            Self::Boolean(flag) => if *flag { "1" } else { "" }.to_owned(),
            Self::Map(_) | Self::Array(_) => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// A map of `keys` (each `"k" + 5 digits`, then `true`), its size in the extended form.
    fn map(keys: impl ExactSizeIterator<Item = String>) -> Vec<u8> {
        let size = keys.len() - 285;
        let mut buffer = vec![
            0xFE,
            u8::try_from(size >> 8).unwrap(),
            u8::try_from(size & 0xFF).unwrap(),
        ];
        for key in keys {
            buffer.push(0x40 | u8::try_from(key.len()).unwrap());
            buffer.extend(key.as_bytes());
            buffer.extend([0x01, 0x07]);
        }
        buffer
    }

    /// A corrupt file's map of ~50,000 keys decodes in linear time: duplicate keys are found
    /// through an index, not a scan per key.
    #[test]
    fn a_large_map_decodes_in_linear_time() {
        let buffer = map((0..49_000).map(|index| format!("k{index:05}")));
        let started = Instant::now();
        let (value, _) = Decoder::new(&buffer, 0).decode(0).unwrap();
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        let Value::Map(entries) = value else { panic!("a map") };
        assert_eq!(entries.len(), 49_000);
    }

    /// A repeated key keeps its first position and takes the later value, as a PHP array.
    #[test]
    fn a_repeated_key_keeps_its_place_and_takes_the_later_value() {
        let keys = (0..300).map(|index| format!("k{:05}", if index == 299 { 0 } else { index }));
        let mut buffer = map(keys);
        // The repeat's value is `false`.
        let last = buffer.len() - 2;
        buffer[last] = 0x00;
        let (Value::Map(entries), _) = Decoder::new(&buffer, 0).decode(0).unwrap() else {
            panic!("a map")
        };
        assert_eq!(entries.len(), 299);
        assert_eq!(entries[0], ("k00000".to_owned(), Value::Boolean(false)));
        assert_eq!(entries[1].1, Value::Boolean(true));
    }
}
