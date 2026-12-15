//! The PHP behaviours the wire formats and cache keys depend on, reproduced exactly: float strings
//! (`(string) $float`, `json_encode`, `sprintf('%.12F')`), `is_numeric`, the scalar casts the
//! providers apply to a response, `json_encode` itself and PHP's URL encoders. Each is pinned by
//! the `strings.json`, `wire.json` and `providers.json` goldens from the PHP twin.

use std::fmt::Write as _;

use serde_json::Value;

/// The whitespace PHP's numeric strings may start (and, since PHP 8, end) with.
const WHITESPACE: [char; 6] = [' ', '\t', '\n', '\r', '\u{0b}', '\u{0c}'];

/// `(string) $float`: 14 significant digits (`precision = 14`), `E` notation outside
/// `1e-4 ..= 1e15`.
pub(crate) fn float_to_string(value: f64) -> String {
    if value.is_nan() {
        return "NAN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "INF" } else { "-INF" }.to_owned();
    }
    let (digits, decpt) = decimal_digits(&format!("{:.13e}", value.abs()));
    gcvt(value.is_sign_negative(), &digits, decpt, 14, 'E')
}

/// A finite float as `json_encode` writes it (`serialize_precision = -1`): the shortest digits
/// that read back the same, `e` notation outside `1e-4 ..= 1e17`, no `.0` on a whole number.
///
/// The shortest digits come from ryu, which breaks a tie between two equally short forms as
/// PHP's `zend_dtoa` does (`1781408270006257.25` → `…257.2`); Rust's `{:e}` rounds it up.
pub(crate) fn json_float(value: f64) -> String {
    let mut buffer = ryu::Buffer::new();
    let (digits, decpt) = decimal_digits(buffer.format_finite(value.abs()));
    gcvt(value.is_sign_negative(), &digits, decpt, 17, 'e')
}

/// The significant digits of a formatted float (`48.1`, `0.001`, `4.81e1`, `1e-7`), leading and
/// trailing zeros removed, and the position of the decimal point (`0.d1d2… × 10^decpt`).
fn decimal_digits(formatted: &str) -> (String, i32) {
    let (mantissa, exponent) = formatted.split_once(['e', 'E']).unwrap_or((formatted, "0"));
    let exponent: i32 = exponent.parse().unwrap_or(0);
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits: String = whole
        .chars()
        .chain(fraction.chars())
        .filter(char::is_ascii_digit)
        .collect();
    let significant = digits.trim_start_matches('0');
    let leading = i32::try_from(digits.len() - significant.len()).unwrap_or(0);
    let significant = significant.trim_end_matches('0');
    if significant.is_empty() {
        return ("0".to_owned(), 1);
    }
    let whole = i32::try_from(whole.len()).unwrap_or(0);
    (significant.to_owned(), whole + exponent - leading)
}

/// `php_gcvt`: the digits in fixed notation, or exponential when the point is too far out.
fn gcvt(negative: bool, digits: &str, decpt: i32, ndigit: i32, exponent_char: char) -> String {
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    if digits == "0" {
        out.push('0');
        return out;
    }
    if decpt < -3 || decpt > ndigit {
        let exponent = decpt - 1;
        let mut chars = digits.chars();
        if let Some(first) = chars.next() {
            out.push(first);
        }
        out.push('.');
        let rest: String = chars.collect();
        out.push_str(if rest.is_empty() { "0" } else { &rest });
        out.push(exponent_char);
        out.push(if exponent < 0 { '-' } else { '+' });
        out.push_str(&exponent.unsigned_abs().to_string());
    } else if decpt <= 0 {
        out.push_str("0.");
        for _ in decpt..0 {
            out.push('0');
        }
        out.push_str(digits);
    } else {
        let point = usize::try_from(decpt).unwrap_or(0);
        let integer: String = digits.chars().take(point).collect();
        out.push_str(&integer);
        for _ in integer.len()..point {
            out.push('0');
        }
        let fraction: String = digits.chars().skip(point).collect();
        if !fraction.is_empty() {
            out.push('.');
            out.push_str(&fraction);
        }
    }
    out
}

/// The PHP twin's `Decimal::format`: `(string) $float`, but plain decimal digits where that
/// would use `E` notation (`sprintf('%.12F')` without trailing zeros), and never `-0`.
pub(crate) fn decimal(value: f64) -> String {
    let mut plain = float_to_string(value);
    if plain.contains(['e', 'E']) {
        let fixed = format!("{value:.12}");
        fixed.trim_end_matches('0').trim_end_matches('.').clone_into(&mut plain);
    }
    if plain == "-0" { "0".to_owned() } else { plain }
}

/// The length of the number at the start of `text` (sign, digits, fraction, exponent) and
/// whether it is an integer. `None` when no digit leads.
fn number_prefix(text: &str) -> Option<(usize, bool)> {
    let bytes = text.as_bytes();
    let mut end = 0;
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        end = 1;
    }
    let digits_start = end;
    while bytes.get(end).is_some_and(u8::is_ascii_digit) {
        end += 1;
    }
    let mut integer = true;
    let mut seen_digit = end > digits_start;
    if bytes.get(end) == Some(&b'.') {
        let mut fraction_end = end + 1;
        while bytes.get(fraction_end).is_some_and(u8::is_ascii_digit) {
            fraction_end += 1;
        }
        if fraction_end > end + 1 || seen_digit {
            seen_digit |= fraction_end > end + 1;
            integer = false;
            end = fraction_end;
        }
    }
    if !seen_digit {
        return None;
    }
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let mut exponent_end = end + 1;
        if matches!(bytes.get(exponent_end), Some(b'+' | b'-')) {
            exponent_end += 1;
        }
        let exponent_digits = exponent_end;
        while bytes.get(exponent_end).is_some_and(u8::is_ascii_digit) {
            exponent_end += 1;
        }
        if exponent_end > exponent_digits {
            integer = false;
            end = exponent_end;
        }
    }
    Some((end, integer))
}

/// `is_numeric($string)`: optional surrounding whitespace around one whole number.
pub(crate) fn is_numeric_str(text: &str) -> bool {
    let trimmed = text.trim_start_matches(WHITESPACE);
    number_prefix(trimmed).is_some_and(|(end, _)| trimmed[end..].trim_end_matches(WHITESPACE).is_empty())
}

/// `(float) $string`: the leading number, `0` when none leads.
pub(crate) fn float_cast_str(raw: &str) -> f64 {
    let trimmed = raw.trim_start_matches(WHITESPACE);
    number_prefix(trimmed)
        .and_then(|(end, _)| trimmed[..end].parse::<f64>().ok())
        .unwrap_or(0.0)
}

/// `(int) $string`: the leading number, truncated, saturating out of range; `0` when none leads.
pub(crate) fn int_cast_str(raw: &str) -> i64 {
    let trimmed = raw.trim_start_matches(WHITESPACE);
    match number_prefix(trimmed) {
        None => 0,
        Some((end, true)) => {
            let prefix = &trimmed[..end];
            prefix
                .parse::<i64>()
                .unwrap_or(if prefix.starts_with('-') { i64::MIN } else { i64::MAX })
        }
        Some((end, false)) => {
            let value = trimmed[..end].parse::<f64>().unwrap_or(0.0);
            // A numeric string saturates where a float would not fit: PHP caps it the same way.
            #[allow(clippy::cast_possible_truncation)]
            let truncated = if value.is_nan() { 0 } else { value.trunc() as i64 };
            truncated
        }
    }
}

/// `(int) $float`. PHP warns about (and Laravel turns into an exception) a float no integer can
/// hold, so that is `None`.
pub(crate) fn int_cast_float(value: f64) -> Option<i64> {
    // 2^63 is exactly representable; i64::MAX as f64 rounds up to it.
    const LIMIT: f64 = 9_223_372_036_854_775_808.0;
    if value.is_nan() || value >= LIMIT || value < -LIMIT {
        return None;
    }
    #[allow(clippy::cast_possible_truncation)]
    Some(value.trunc() as i64)
}

/// PHP's `round()`: half away from zero.
pub(crate) fn round(value: f64) -> f64 {
    value.round()
}

/// A decoded JSON number as PHP holds it: an integer when it fits in 64 signed bits.
pub(crate) fn as_php_int(value: &Value) -> Option<i64> {
    value.as_i64()
}

/// `is_numeric($value)` for a decoded JSON value.
pub(crate) fn is_numeric(value: &Value) -> bool {
    match value {
        Value::Number(_) => true,
        Value::String(text) => is_numeric_str(text),
        _ => false,
    }
}

/// `(float) $value` for a decoded JSON value. An array is `1.0` unless empty, as in PHP.
pub(crate) fn float_cast(value: &Value) -> f64 {
    match value {
        Value::Null => 0.0,
        Value::Bool(flag) => f64::from(u8::from(*flag)),
        Value::Number(number) => number.as_f64().unwrap_or(0.0),
        Value::String(text) => float_cast_str(text),
        Value::Array(items) => f64::from(u8::from(!items.is_empty())),
        Value::Object(map) => f64::from(u8::from(!map.is_empty())),
    }
}

/// `(string) $value` for a decoded JSON value. PHP warns about (and Laravel turns into an
/// exception) an array cast to a string, so that is `None`.
pub(crate) fn string_cast(value: &Value) -> Option<String> {
    match value {
        Value::Null => Some(String::new()),
        Value::Bool(flag) => Some(if *flag { "1" } else { "" }.to_owned()),
        Value::Number(number) => Some(number_string(number)),
        Value::String(text) => Some(text.clone()),
        Value::Array(_) | Value::Object(_) => None,
    }
}

/// A decoded JSON number as `(string)` writes it: integers as they are, floats PHP's way.
fn number_string(number: &serde_json::Number) -> String {
    match number.as_i64() {
        Some(integer) => integer.to_string(),
        None => float_to_string(number.as_f64().unwrap_or(0.0)),
    }
}

/// Whether PHP's `array_filter` keeps the string: everything but `""` and `"0"`.
pub(crate) fn truthy(text: &str) -> bool {
    !text.is_empty() && text != "0"
}

/// `implode($glue, array_filter($parts))`.
pub(crate) fn join_filtered(glue: &str, parts: &[&str]) -> String {
    parts
        .iter()
        .copied()
        .filter(|part| truthy(part))
        .collect::<Vec<_>>()
        .join(glue)
}

/// PHP's `trim()` with its default characters.
pub(crate) fn trim(text: &str) -> &str {
    text.trim_matches([' ', '\t', '\n', '\r', '\0', '\u{0b}'])
}

/// `data_get($decoded, 'a.b.0')`: objects by key, lists by index.
pub(crate) fn data_get<'a>(value: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(value, |current, segment| match current {
        Value::Object(map) => map.get(segment),
        Value::Array(items) => segment.parse::<usize>().ok().and_then(|index| items.get(index)),
        _ => None,
    })
}

/// Whether PHP holds the value as an array (`is_array`): a JSON object or list.
pub(crate) fn is_array(value: &Value) -> bool {
    matches!(value, Value::Array(_) | Value::Object(_))
}

/// `$array[$key] ?? null` on a decoded JSON value: a PHP array's string or integer key.
pub(crate) fn key<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key),
        Value::Array(items) => key.parse::<usize>().ok().and_then(|index| items.get(index)),
        _ => None,
    }
    .filter(|found| !found.is_null())
}

/// `rawurlencode()`: everything but letters, digits and `-_.~` percent-encoded.
pub(crate) fn rawurlencode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(char::from(byte));
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// `urlencode()`: as [`rawurlencode`], but a space is `+` and `~` is encoded.
pub(crate) fn urlencode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
            out.push(char::from(byte));
        } else if byte == b' ' {
            out.push('+');
        } else {
            let _ = write!(out, "%{byte:02X}");
        }
    }
    out
}

/// How [`json_encode`] writes: PHP's flags that change the bytes.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct JsonFlags {
    /// `JSON_UNESCAPED_UNICODE`.
    pub unescaped_unicode: bool,
    /// `JSON_UNESCAPED_SLASHES`.
    pub unescaped_slashes: bool,
    /// `JSON_PRETTY_PRINT`: four spaces, `": "`.
    pub pretty: bool,
}

/// `json_encode($value, $flags)` for a value whose floats are `f64` numbers. A float that isn't
/// finite (which `json_encode` refuses) is written as `0`, PHP's partial output.
pub(crate) fn json_encode(value: &Value, flags: JsonFlags) -> String {
    let mut out = String::new();
    write_json(value, flags, 0, &mut out);
    out
}

fn write_json(value: &Value, flags: JsonFlags, depth: usize, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(flag) => out.push_str(if *flag { "true" } else { "false" }),
        Value::Number(number) => {
            if number.is_f64() {
                let float = number.as_f64().unwrap_or(0.0);
                out.push_str(&if float.is_finite() {
                    json_float(float)
                } else {
                    "0".to_owned()
                });
            } else {
                out.push_str(&number.to_string());
            }
        }
        Value::String(text) => write_json_string(text, flags, out),
        Value::Array(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                newline(flags, depth + 1, out);
                write_json(item, flags, depth + 1, out);
            }
            newline(flags, depth, out);
            out.push(']');
        }
        Value::Object(map) => {
            if map.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (index, (key, item)) in map.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                newline(flags, depth + 1, out);
                write_json_string(key, flags, out);
                out.push_str(if flags.pretty { ": " } else { ":" });
                write_json(item, flags, depth + 1, out);
            }
            newline(flags, depth, out);
            out.push('}');
        }
    }
}

fn newline(flags: JsonFlags, depth: usize, out: &mut String) {
    if flags.pretty {
        out.push('\n');
        for _ in 0..depth {
            out.push_str("    ");
        }
    }
}

fn write_json_string(text: &str, flags: JsonFlags, out: &mut String) {
    out.push('"');
    for character in text.chars() {
        match character {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '/' if !flags.unescaped_slashes => out.push_str("\\/"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            character if u32::from(character) < 0x20 || (u32::from(character) > 0x7f && !flags.unescaped_unicode) => {
                let mut units = [0_u16; 2];
                for unit in character.encode_utf16(&mut units) {
                    let _ = write!(out, "\\u{unit:04x}");
                }
            }
            character => out.push(character),
        }
    }
    out.push('"');
}

/// A float as a JSON number in a [`Value`], `null` when it isn't finite.
pub(crate) fn float_value(value: f64) -> Value {
    serde_json::Number::from_f64(value).map_or(Value::Null, Value::Number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floats_follow_php() {
        assert_eq!(float_to_string(1.0), "1");
        assert_eq!(float_to_string(0.1 + 0.2), "0.3");
        assert_eq!(float_to_string(1e20), "1.0E+20");
        assert_eq!(float_to_string(1e-5), "1.0E-5");
        assert_eq!(float_to_string(f64::NAN), "NAN");
        assert_eq!(float_to_string(f64::INFINITY), "INF");
        assert_eq!(float_to_string(f64::NEG_INFINITY), "-INF");
        assert_eq!(json_float(48.0), "48");
        assert_eq!(json_float(1e-5), "1.0e-5");
        assert_eq!(json_float(-0.0), "-0");
        assert_eq!(json_float(1_781_408_270_006_257.0 + 0.25), "1781408270006257.2");
        assert_eq!(json_float(0.001), "0.001");
        assert_eq!(json_float(1e-7), "1.0e-7");
        assert_eq!(json_float(48.1486), "48.1486");
        assert_eq!(json_float(1e17), "1.0e+17");
        assert_eq!(json_float(123_456.0), "123456");
        assert_eq!(decimal(-1e-13), "0");
        assert_eq!(round(2.5), 3.0);
        assert_eq!(round(-2.5), -3.0);
    }

    #[test]
    fn casts_follow_php() {
        assert!(is_numeric_str(" 5 "));
        assert!(is_numeric_str("5."));
        assert!(!is_numeric_str("."));
        assert!(!is_numeric_str("1e"));
        assert!(!is_numeric_str(""));
        assert_eq!(int_cast_str("-99999999999999999999"), i64::MIN);
        assert_eq!(int_cast_str("99999999999999999999"), i64::MAX);
        assert_eq!(int_cast_str("1e30"), i64::MAX);
        assert_eq!(int_cast_str("120.9"), 120);
        assert_eq!(int_cast_str("x"), 0);
        assert_eq!(int_cast_float(1e30), None);
        assert_eq!(int_cast_float(f64::NAN), None);
        assert_eq!(int_cast_float(-2.9), Some(-2));
        assert!((float_cast_str("48.1abc") - 48.1).abs() < f64::EPSILON);
        assert!((float_cast(&serde_json::json!([1])) - 1.0).abs() < f64::EPSILON);
        assert!((float_cast(&serde_json::json!({})) - 0.0).abs() < f64::EPSILON);
        assert!((float_cast(&serde_json::json!(true)) - 1.0).abs() < f64::EPSILON);
        assert_eq!(string_cast(&serde_json::json!(1.5)).as_deref(), Some("1.5"));
        assert_eq!(string_cast(&serde_json::json!(false)).as_deref(), Some(""));
        assert_eq!(string_cast(&serde_json::json!(["x"])), None);
        assert!(!is_numeric(&serde_json::json!(true)));
        assert_eq!(join_filtered(", ", &["a", "", "0", "b"]), "a, b");
        assert_eq!(trim("\t x \0"), "x");
        assert!(is_array(&serde_json::json!([])));
        assert!(!is_array(&serde_json::json!("x")));
        assert_eq!(key(&serde_json::json!({"a": null}), "a"), None);
        assert_eq!(key(&serde_json::json!([1, 2]), "1"), Some(&serde_json::json!(2)));
        assert_eq!(key(&serde_json::json!("x"), "1"), None);
        assert_eq!(as_php_int(&serde_json::json!(u64::MAX)), None);
    }

    #[test]
    fn encoders_follow_php() {
        assert_eq!(rawurlencode("a b+c/d~"), "a%20b%2Bc%2Fd~");
        assert_eq!(urlencode("a b+c/d~"), "a+b%2Bc%2Fd%7E");
        let value = serde_json::json!({"a": "\u{1}\u{8}\u{c}\n\r\t\\\"/", "b": [1.5, -2, null, false, 2.0], "c": "😀", "d": {}, "e": []});
        assert_eq!(
            json_encode(&value, JsonFlags::default()),
            r#"{"a":"\u0001\b\f\n\r\t\\\"\/","b":[1.5,-2,null,false,2],"c":"\ud83d\ude00","d":{},"e":[]}"#
        );
        let pretty = JsonFlags {
            pretty: true,
            unescaped_slashes: true,
            unescaped_unicode: true,
        };
        assert_eq!(
            json_encode(&serde_json::json!({"a": [1], "b": "é/"}), pretty),
            "{\n    \"a\": [\n        1\n    ],\n    \"b\": \"é/\"\n}"
        );
        assert_eq!(float_value(f64::NAN), Value::Null);
        let mut out = String::new();
        write_json(&serde_json::json!(f64::MAX), JsonFlags::default(), 0, &mut out);
        assert_eq!(out, "1.7976931348623157e+308");
    }
}
