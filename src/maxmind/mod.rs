//! A reader for MaxMind DB (`.mmdb`) files: GeoLite2 and GeoIP2 databases, read locally with no
//! network call. It is the PHP twin's own reader, ported: no third-party MaxMind library.

mod decoder;

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::Path;
use std::sync::{Arc, LazyLock, Mutex, RwLock};

use serde_json::Value as Json;

use crate::GeolocationError;
use crate::php;

use self::decoder::Decoder;

const METADATA_MARKER: &[u8] = b"\xab\xcd\xefMaxMind.com";
const DATA_SECTION_SEPARATOR: usize = 16;

/// The largest database file the reader loads (GeoIP2 City is about 130 MB).
const MAX_FILE_BYTES: u64 = 1024 * 1024 * 1024;

/// A value from a MaxMind DB data section.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    /// A map, in the file's key order (a repeated key keeps its first place, with the last
    /// value).
    Map(Vec<(String, Value)>),
    /// An array.
    Array(Vec<Value>),
    /// A UTF-8 string.
    String(String),
    /// Raw bytes (and a "UTF-8 string" that isn't valid UTF-8).
    Bytes(Vec<u8>),
    /// An unsigned integer that fits a signed 64-bit integer.
    Uint(u64),
    /// A wider unsigned integer, as `0x…` hex (how the PHP twin keeps it).
    BigUint(String),
    /// A signed 32-bit integer.
    Int(i64),
    /// A double.
    Double(f64),
    /// A single-precision float.
    Float(f32),
    /// A boolean.
    Boolean(bool),
}

impl Value {
    /// The map entry `key`, when this is a map.
    pub fn get(&self, key: &str) -> Option<&Self> {
        match self {
            Self::Map(entries) => entries.iter().find(|(name, _)| name == key).map(|(_, value)| value),
            _ => None,
        }
    }

    /// The value as JSON, the way PHP holds the decoded record: numbers as numbers, wide
    /// integers as `0x…` strings, bytes as (lossy) text.
    pub fn to_json(&self) -> Json {
        match self {
            Self::Map(entries) => Json::Object(
                entries
                    .iter()
                    .map(|(key, value)| (key.clone(), value.to_json()))
                    .collect(),
            ),
            Self::Array(items) => Json::Array(items.iter().map(Self::to_json).collect()),
            Self::String(text) => Json::String(text.clone()),
            Self::Bytes(bytes) => Json::String(String::from_utf8_lossy(bytes).into_owned()),
            Self::Uint(value) => Json::from(*value),
            Self::BigUint(hex) => Json::String(hex.clone()),
            Self::Int(value) => Json::from(*value),
            Self::Double(value) => php::float_value(*value),
            Self::Float(value) => php::float_value(f64::from(*value)),
            Self::Boolean(flag) => Json::Bool(*flag),
        }
    }
}

/// A database's metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Metadata {
    /// The search tree's node count.
    pub node_count: u64,
    /// Bits per tree record: 24, 28 or 32.
    pub record_size: u64,
    /// 4 or 6.
    pub ip_version: i64,
    /// The database type (`GeoLite2-City`).
    pub database_type: String,
    /// Bytes per tree node.
    pub node_byte_size: u64,
    /// The search tree's size in bytes.
    pub search_tree_size: u64,
}

impl Metadata {
    fn from_map(map: &Value) -> Result<Self, GeolocationError> {
        let Value::Map(entries) = map else {
            return Err(GeolocationError::corrupt("metadata is not a map"));
        };
        let field = |key: &str| {
            entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value)
                .ok_or_else(|| GeolocationError::corrupt(format!("metadata is missing [{key}]")))
        };
        let (node_count, record_size, ip_version) = (
            int_cast(field("node_count")?),
            int_cast(field("record_size")?),
            int_cast(field("ip_version")?),
        );
        let database_type = field("database_type")?
            .to_php_string()
            .ok_or_else(|| GeolocationError::corrupt("metadata [database_type] is not a string"))?;
        if ![24, 28, 32].contains(&record_size) {
            return Err(GeolocationError::corrupt(format!(
                "unsupported record size [{record_size}]"
            )));
        }
        let node_count =
            u64::try_from(node_count).map_err(|_| GeolocationError::corrupt("metadata [node_count] is negative"))?;
        let record_size = record_size.unsigned_abs();
        let node_byte_size = record_size * 2 / 8;
        Ok(Self {
            node_count,
            record_size,
            ip_version,
            database_type,
            node_byte_size,
            search_tree_size: node_count
                .checked_mul(node_byte_size)
                .ok_or_else(GeolocationError::truncated)?,
        })
    }

    /// Where the data section starts.
    pub fn data_section_start(&self) -> u64 {
        self.search_tree_size + DATA_SECTION_SEPARATOR as u64
    }
}

/// PHP's `(int)` of a decoded value.
fn int_cast(value: &Value) -> i64 {
    match value {
        Value::Uint(value) => i64::try_from(*value).unwrap_or(i64::MAX),
        Value::Int(value) => *value,
        Value::Double(value) => php::int_cast_float(*value).unwrap_or(0),
        Value::Float(value) => php::int_cast_float(f64::from(*value)).unwrap_or(0),
        Value::Boolean(flag) => i64::from(*flag),
        Value::String(text) | Value::BigUint(text) => php::int_cast_str(text),
        Value::Bytes(bytes) => php::int_cast_str(&String::from_utf8_lossy(bytes)),
        Value::Map(entries) => i64::from(!entries.is_empty()),
        Value::Array(items) => i64::from(!items.is_empty()),
    }
}

/// An open MaxMind DB file.
///
/// ```no_run
/// use geolocation_for_rust_laravel::maxmind::Reader;
///
/// # async fn example() -> Result<(), geolocation_for_rust_laravel::GeolocationError> {
/// let reader = Reader::open("storage/app/geolocation/GeoLite2-City.mmdb").await?;
/// if let Some(record) = reader.get("81.2.69.142")? {
///     println!("{:?}", record.get("city"));
/// }
/// # Ok(()) }
/// ```
#[derive(Debug)]
pub struct Reader {
    buffer: Vec<u8>,
    metadata: Metadata,
}

impl Reader {
    /// Reads the whole file at `path`.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::DatabaseUnreadable`] when the file is missing, unreadable, empty or
    /// over 1 GiB; [`GeolocationError::InvalidDatabase`] when its metadata is corrupt.
    pub async fn open(path: impl AsRef<Path>) -> Result<Self, GeolocationError> {
        let path = path.as_ref();
        let unreadable = || GeolocationError::DatabaseUnreadable {
            path: Some(path.to_string_lossy().into_owned()).filter(|path| !path.is_empty()),
        };
        let metadata = tokio::fs::metadata(path).await.map_err(|_| unreadable())?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_FILE_BYTES {
            return Err(unreadable());
        }
        let buffer = tokio::fs::read(path).await.map_err(|_| unreadable())?;
        #[cfg(test)]
        if let Ok(mut opened) = tests::OPENED.lock() {
            opened.push(path.to_path_buf());
        }
        Self::from_bytes(buffer)
    }

    /// A reader over a database already in memory.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::InvalidDatabase`] when the metadata is missing or corrupt.
    pub fn from_bytes(buffer: Vec<u8>) -> Result<Self, GeolocationError> {
        let marker = buffer
            .windows(METADATA_MARKER.len())
            .rposition(|window| window == METADATA_MARKER)
            .ok_or_else(|| GeolocationError::corrupt("metadata marker not found"))?;
        let start = marker + METADATA_MARKER.len();
        let (map, _) = Decoder::new(buffer.get(start..).unwrap_or_default(), 0).decode(0)?;
        let metadata = Metadata::from_map(&map)?;
        Ok(Self { buffer, metadata })
    }

    /// The database's metadata.
    pub fn metadata(&self) -> &Metadata {
        &self.metadata
    }

    /// The record for `ip`: `None` for an address that isn't valid, isn't in the database, or
    /// whose record isn't a map (and for an IPv6 address in an IPv4 database).
    ///
    /// # Errors
    ///
    /// [`GeolocationError::InvalidDatabase`] when the search tree or the record is corrupt.
    pub fn get(&self, ip: &str) -> Result<Option<Value>, GeolocationError> {
        let Ok(address) = ip.parse::<IpAddr>() else {
            return Ok(None);
        };
        let (bytes, is_ipv4) = match address {
            IpAddr::V4(v4) => (v4.octets().to_vec(), true),
            IpAddr::V6(v6) => (v6.octets().to_vec(), false),
        };
        if !is_ipv4 && self.metadata.ip_version == 4 {
            return Ok(None);
        }
        let Some(pointer) = self.find_address_pointer(&bytes, is_ipv4)? else {
            return Ok(None);
        };
        let record = self.resolve_data_pointer(pointer)?;
        Ok(matches!(record, Value::Map(_)).then_some(record))
    }

    fn find_address_pointer(&self, bytes: &[u8], is_ipv4: bool) -> Result<Option<u64>, GeolocationError> {
        let node_count = self.metadata.node_count;
        let mut node = 0;
        // An IPv4 address looked up in an IPv6 database starts 96 bits into the tree.
        if is_ipv4 && self.metadata.ip_version == 6 {
            for _ in 0..96 {
                if node >= node_count {
                    break;
                }
                node = self.read_node(node, 0)?;
            }
        }
        for index in 0..bytes.len() * 8 {
            if node >= node_count {
                break;
            }
            let bit = (bytes[index >> 3] >> (7 - (index % 8))) & 1;
            node = self.read_node(node, bit)?;
        }
        if node == node_count {
            return Ok(None);
        }
        if node > node_count {
            return Ok(Some(node));
        }
        Err(GeolocationError::corrupt("search tree walked past the data section"))
    }

    fn read_node(&self, node: u64, bit: u8) -> Result<u64, GeolocationError> {
        let base = node
            .checked_mul(self.metadata.node_byte_size)
            .and_then(|base| usize::try_from(base).ok())
            .ok_or_else(GeolocationError::truncated)?;
        match self.metadata.record_size {
            24 => self.uint_at(if bit == 0 { base } else { base + 3 }, 3),
            28 => {
                let middle = u64::from(self.byte_at(base + 3)?);
                if bit == 0 {
                    Ok(((middle >> 4) << 24) | self.uint_at(base, 3)?)
                } else {
                    Ok(((middle & 0x0F) << 24) | self.uint_at(base + 4, 3)?)
                }
            }
            _ => self.uint_at(if bit == 0 { base } else { base + 4 }, 4),
        }
    }

    fn resolve_data_pointer(&self, pointer: u64) -> Result<Value, GeolocationError> {
        let start = self.metadata.data_section_start();
        let offset = (pointer - self.metadata.node_count)
            .checked_sub(DATA_SECTION_SEPARATOR as u64)
            .and_then(|offset| offset.checked_add(start))
            .and_then(|offset| usize::try_from(offset).ok())
            .ok_or_else(GeolocationError::truncated)?;
        let base = usize::try_from(start).map_err(|_| GeolocationError::truncated())?;
        Ok(Decoder::new(&self.buffer, base).decode(offset)?.0)
    }

    fn byte_at(&self, offset: usize) -> Result<u8, GeolocationError> {
        self.buffer.get(offset).copied().ok_or_else(GeolocationError::truncated)
    }

    fn uint_at(&self, offset: usize, size: usize) -> Result<u64, GeolocationError> {
        let mut value = 0;
        for index in 0..size {
            value = (value << 8) | u64::from(self.byte_at(offset + index)?);
        }
        Ok(value)
    }
}

/// One process-wide reader per database file, reopened when the file changes (its size,
/// modification time or inode), so a `geolocation:db:update` is picked up without a restart.
static READERS: LazyLock<RwLock<HashMap<String, CachedReader>>> = LazyLock::new(RwLock::default);

/// One lock per database file, held while it is opened.
static OPENING: LazyLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = LazyLock::new(Mutex::default);

/// A reader and the file signature it was opened at.
type CachedReader = (String, Arc<Reader>);

/// The reader for `path`, opened once per file version.
///
/// # Errors
///
/// As [`Reader::open`].
pub async fn reader(path: &str) -> Result<Arc<Reader>, GeolocationError> {
    if let Some(reader) = cached(path, &signature(path).await) {
        return Ok(reader);
    }
    // One open per file at a time: the lookups that missed the cache meanwhile wait, then
    // take the reader the first one opened instead of each reading the whole file.
    let opening = OPENING
        .lock()
        .map_or_default(|mut opening| Arc::clone(opening.entry(path.to_owned()).or_default()));
    let _open = opening.lock().await;
    let signature = signature(path).await;
    if let Some(reader) = cached(path, &signature) {
        return Ok(reader);
    }
    // Opened first: a file that fails to open never has its signature recorded.
    let reader = Arc::new(Reader::open(path).await?);
    if let Ok(mut readers) = READERS.write() {
        readers.insert(path.to_owned(), (signature, Arc::clone(&reader)));
    }
    Ok(reader)
}

/// The cached reader for `path`, when it was opened at `signature`.
fn cached(path: &str, signature: &str) -> Option<Arc<Reader>> {
    READERS
        .read()
        .ok()
        .and_then(|readers| readers.get(path).cloned())
        .filter(|(cached, _)| cached == signature)
        .map(|(_, reader)| reader)
}

async fn signature(path: &str) -> String {
    let Ok(metadata) = tokio::fs::metadata(path).await else {
        return String::new();
    };
    let modified = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_nanos());
    format!("{}:{modified}:{}", inode(&metadata), metadata.len())
}

#[cfg(unix)]
fn inode(metadata: &std::fs::Metadata) -> u64 {
    std::os::unix::fs::MetadataExt::ino(metadata)
}

#[cfg(not(unix))]
fn inode(_metadata: &std::fs::Metadata) -> u64 {
    0
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Mutex;

    use super::*;

    /// Every file `Reader::open` read, in order.
    pub(super) static OPENED: LazyLock<Mutex<Vec<PathBuf>>> = LazyLock::new(Mutex::default);

    /// Concurrent lookups that miss the cache (a cold start, a database swap) read the file once,
    /// not once each: a GeoIP2 City file is about 130 MB.
    #[tokio::test]
    async fn concurrent_cold_lookups_open_the_file_once() {
        let path = std::env::temp_dir().join(format!("geolocation-single-flight-{}.mmdb", std::process::id()));
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/GeoIP2-City-Test.mmdb"),
            &path,
        )
        .unwrap();
        let name = path.to_string_lossy().into_owned();
        let (a, b, c, d) = tokio::join!(reader(&name), reader(&name), reader(&name), reader(&name));
        for opened in [a, b, c, d] {
            assert!(opened.is_ok());
        }
        let _ = std::fs::remove_file(&path);
        let opens = OPENED.lock().unwrap().iter().filter(|opened| **opened == path).count();
        assert_eq!(opens, 1);
    }
}
