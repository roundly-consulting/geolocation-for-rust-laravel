//! The MaxMind reader on broken and hostile files: errors, never panics.

use geolocation_for_rust_laravel::GeolocationError;
use geolocation_for_rust_laravel::maxmind::{Reader, Value};

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("{FIXTURES}/{name}")).unwrap()
}

#[tokio::test]
async fn an_unreadable_file_names_its_path() {
    let error = Reader::open("/nonexistent/City.mmdb").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "The MaxMind database at [/nonexistent/City.mmdb] does not exist or is not readable."
    );
    let error = Reader::open(FIXTURES).await.unwrap_err();
    assert!(matches!(error, GeolocationError::DatabaseUnreadable { .. }), "{error}");
}

#[test]
fn garbage_has_no_metadata() {
    let error = Reader::from_bytes(b"not a database".to_vec()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "The MaxMind database is corrupt: metadata marker not found."
    );
}

#[test]
fn a_record_reads_by_key() {
    let reader = Reader::from_bytes(fixture("GeoIP2-City-Test.mmdb")).unwrap();
    let record = reader.get("81.2.69.142").unwrap().unwrap();
    let city = record
        .get("city")
        .and_then(|city| city.get("names"))
        .and_then(|names| names.get("en"));
    assert_eq!(city, Some(&Value::String("London".into())));
    assert_eq!(record.get("nope"), None);
    assert_eq!(Value::Boolean(true).get("x"), None);
    assert_eq!(reader.get("not an ip").unwrap(), None);
    assert_eq!(reader.metadata().ip_version, 6);
}

/// Every truncation and thousands of byte flips: each lookup answers or errors.
#[test]
fn damaged_databases_error_instead_of_panicking() {
    let ips = [
        "81.2.69.142",
        "2001:218::1",
        "1.1.1.1",
        "::1.1.1.0",
        "::2:0:40",
        "175.16.199.0",
    ];
    for name in [
        "GeoIP2-City-Test.mmdb",
        "MaxMind-DB-test-decoder.mmdb",
        "MaxMind-DB-test-ipv4-24.mmdb",
    ] {
        let pristine = fixture(name);
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for cut in (0..pristine.len()).step_by(pristine.len() / 97 + 1) {
            if let Ok(reader) = Reader::from_bytes(pristine[..cut].to_vec()) {
                for ip in ips {
                    let _ = reader.get(ip);
                }
            }
        }
        for _ in 0..400 {
            let mut damaged = pristine.clone();
            for _ in 0..4 {
                let at = usize::try_from(next() % damaged.len() as u64).unwrap();
                damaged[at] = u8::try_from(next() & 0xff).unwrap();
            }
            if let Ok(reader) = Reader::from_bytes(damaged) {
                for ip in ips {
                    let _ = reader.get(ip);
                }
            }
        }
    }
}
