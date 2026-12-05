//! The public halves of the PHP goldens: geometry, the wire form of every value, cache keys,
//! the MaxMind reader, every error message and the coordinates rule.

use geolocation_for_rust_laravel::maxmind::{Reader, Value as Record};
use geolocation_for_rust_laravel::{
    BoundingBox, Coordinates, Distance, DistanceQuery, DistanceType, GeolocationError, GeolocationQuery, Location,
    ValidCoordinates, redact,
};
use laravel::validation::InputValue;
use serde::Serialize;
use serde_json::{Map, Value, json};

const DIR: &str = env!("CARGO_MANIFEST_DIR");

fn golden(name: &str) -> Value {
    testing_for_rust_laravel::goldens::json(DIR, &format!("contract/{name}"))
}

/// A float as the goldens write it: JSON text, or NAN and the infinities by name.
fn float(text: &str) -> f64 {
    match text {
        "NAN" => f64::NAN,
        "INF" => f64::INFINITY,
        "-INF" => f64::NEG_INFINITY,
        other => other.parse().unwrap(),
    }
}

fn pair(value: &Value) -> (f64, f64) {
    (float(value[0].as_str().unwrap()), float(value[1].as_str().unwrap()))
}

fn point(value: &Value) -> Coordinates {
    let (latitude, longitude) = pair(value);
    Coordinates::new(latitude, longitude).unwrap()
}

/// The PHP twin's comparator: same keys in the same order, numbers within 1e-12 (absolute or
/// relative: libm's trigonometry may differ in the last bit), JSON strings by content.
fn close(expected: &Value, actual: &Value) -> bool {
    match (expected, actual) {
        (Value::Object(left), Value::Object(right)) => {
            left.keys().eq(right.keys()) && left.iter().all(|(key, value)| close(value, &right[key]))
        }
        (Value::Array(left), Value::Array(right)) => {
            left.len() == right.len() && left.iter().zip(right).all(|(left, right)| close(left, right))
        }
        (Value::Number(left), Value::Number(right)) => {
            let (left, right) = (left.as_f64().unwrap(), right.as_f64().unwrap());
            let difference = (left - right).abs();
            difference <= 1e-12 || difference <= 1e-12 * left.abs().max(right.abs())
        }
        (Value::String(left), Value::String(right)) if left != right => {
            match (
                serde_json::from_str::<Value>(left),
                serde_json::from_str::<Value>(right),
            ) {
                (Ok(left), Ok(right)) if !left.is_string() => close(&left, &right),
                _ => false,
            }
        }
        _ => expected == actual,
    }
}

fn number(value: f64) -> Value {
    serde_json::from_str(&serde_json::to_string(&json!(value)).unwrap()).unwrap()
}

#[test]
fn the_geometry_matches_the_php_twin() {
    let geometry = golden("geometry.json");
    let probes: Vec<Coordinates> = geometry["probes"].as_array().unwrap().iter().map(point).collect();
    assert_eq!(geometry["pairs"].as_array().unwrap().len(), 256);
    for case in geometry["pairs"].as_array().unwrap() {
        let (from, to) = (point(&case["from"]), point(&case["to"]));
        assert!(
            close(
                &number(float(case["distance"].as_str().unwrap())),
                &number(from.distance_to(&to))
            ),
            "{case}"
        );
        assert!(
            close(
                &number(float(case["bearing"].as_str().unwrap())),
                &number(from.bearing_to(&to))
            ),
            "{case}"
        );
        assert!(
            close(&case["midpoint"], &json!(from.midpoint_to(&to).to_json())),
            "{case}"
        );
        assert_eq!(from.near(&to, 1000.0), case["near_1000"].as_bool().unwrap(), "{case}");
    }
    for case in geometry["boxes"].as_array().unwrap() {
        let center = point(&case["center"]);
        let radius = float(case["radius"].as_str().unwrap());
        match center.bounding_box(radius) {
            Ok(bounds) => {
                assert!(
                    close(&case["json"], &json!(bounds.to_json())),
                    "{case} {}",
                    bounds.to_json()
                );
                assert_eq!(
                    bounds.crosses_antimeridian(),
                    case["crosses"].as_bool().unwrap(),
                    "{case}"
                );
                let contains: Vec<bool> = probes.iter().map(|probe| bounds.contains(probe)).collect();
                assert_eq!(json!(contains), case["contains"], "{case}");
            }
            Err(error) => assert_eq!(error.to_string(), case["error"].as_str().unwrap(), "{case}"),
        }
    }
    for case in geometry["within"].as_array().unwrap() {
        let polygon: Vec<Coordinates> = geometry["polygons"][case["polygon"].as_str().unwrap()]
            .as_array()
            .unwrap()
            .iter()
            .map(point)
            .collect();
        assert_eq!(
            point(&case["point"]).within(&polygon),
            case["within"].as_bool().unwrap(),
            "{case}"
        );
    }
    for case in geometry["construct"].as_array().unwrap() {
        let (latitude, longitude) = pair(&case["input"]);
        match Coordinates::new(latitude, longitude) {
            Ok(point) => assert_eq!(point.to_json(), case["json"].as_str().unwrap()),
            Err(error) => assert_eq!(error.to_string(), case["error"].as_str().unwrap()),
        }
    }
}

/// `json_encode($value, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)` for ASCII values.
fn pretty(value: &impl Serialize) -> String {
    let mut out = Vec::new();
    let mut serializer =
        serde_json::Serializer::with_formatter(&mut out, serde_json::ser::PrettyFormatter::with_indent(b"    "));
    value.serialize(&mut serializer).unwrap();
    String::from_utf8(out).unwrap()
}

#[test]
fn every_value_has_the_php_wire_form() {
    let wire = golden("wire.json");
    for case in wire["encode"].as_array().unwrap() {
        let input = &case["input"];
        let (json, unescaped, printed) = match case["kind"].as_str().unwrap() {
            "coordinates" => {
                let value = point(input);
                (value.to_json(), serde_json::to_string(&value).unwrap(), pretty(&value))
            }
            "bounding_box" => {
                let value = BoundingBox {
                    south_west: point(&json!([input[0], input[1]])),
                    north_east: point(&json!([input[2], input[3]])),
                };
                (value.to_json(), serde_json::to_string(&value).unwrap(), pretty(&value))
            }
            "location" => {
                let value = Location::from_value(input).unwrap();
                (
                    value.to_json(),
                    serde_json::to_string(&value).unwrap(),
                    value.to_json_pretty(),
                )
            }
            _ => {
                let value = Distance::from_value(input).unwrap();
                (value.to_json(), serde_json::to_string(&value).unwrap(), pretty(&value))
            }
        };
        assert_eq!(json, case["json"].as_str().unwrap(), "{case}");
        assert_eq!(unescaped, case["json_unescaped"].as_str().unwrap(), "{case}");
        assert_eq!(printed, case["pretty"].as_str().unwrap(), "{case}");
    }
    for case in wire["locations"].as_array().unwrap() {
        let payload: Value = serde_json::from_str(case["payload"].as_str().unwrap()).unwrap();
        let read = Location::from_value(&payload).map(|location| location.to_json());
        assert_eq!(read.as_deref(), case["result"].as_str(), "{case}");
    }
    for case in wire["distances"].as_array().unwrap() {
        let payload: Value = serde_json::from_str(case["payload"].as_str().unwrap()).unwrap();
        let read = Distance::from_value(&payload).map(|distance| distance.to_json());
        assert_eq!(read.as_deref(), case["result"].as_str(), "{case}");
    }
    for case in wire["empty"].as_array().unwrap() {
        let location = Location::from_value(&case["input"]).unwrap();
        assert_eq!(location.is_empty(), case["empty"].as_bool().unwrap(), "{case}");
    }
}

#[test]
fn cache_keys_match_the_php_twin() {
    let strings = golden("strings.json");
    for case in strings["location_keys"].as_array().unwrap() {
        let text = |key: &str| case[key].as_str().map(str::to_owned);
        let query = GeolocationQuery {
            ip_address: text("ip"),
            latitude: case["latitude"].as_str().map(float),
            longitude: case["longitude"].as_str().map(float),
            address: text("address"),
        };
        assert_eq!(query.cache_key(), case["hash"].as_str().unwrap(), "{case}");
    }
    for case in strings["distance_keys"].as_array().unwrap() {
        let kind: DistanceType = case["type"].as_str().unwrap().parse().unwrap();
        let query = DistanceQuery::between(point(&case["from"]), point(&case["to"]), kind);
        assert_eq!(query.cache_key(), case["hash"].as_str().unwrap(), "{case}");
    }
}

/// The PHP twin's record normalisation: bytes that aren't UTF-8 as `hex:…`, an empty map as
/// PHP's empty array.
fn normalise(record: &Record) -> Value {
    match record {
        Record::Map(entries) if entries.is_empty() => json!([]),
        Record::Map(entries) => Value::Object(
            entries
                .iter()
                .map(|(key, value)| (key.clone(), normalise(value)))
                .collect::<Map<_, _>>(),
        ),
        Record::Array(items) => Value::Array(items.iter().map(normalise).collect()),
        Record::Bytes(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => json!(text),
            Err(_) => json!(format!("hex:{}", hex(bytes))),
        },
        other => other.to_json(),
    }
}

fn hex(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

#[tokio::test]
async fn the_maxmind_reader_matches_the_php_twin() {
    let mmdb = golden("mmdb.json");
    assert_eq!(mmdb.as_array().unwrap().len(), 4);
    for database in mmdb.as_array().unwrap() {
        let file = database["file"].as_str().unwrap();
        let reader = Reader::open(format!("{DIR}/tests/fixtures/{file}")).await.unwrap();
        let metadata = reader.metadata();
        assert_eq!(
            json!({
                "node_count": metadata.node_count,
                "record_size": metadata.record_size,
                "ip_version": metadata.ip_version,
                "database_type": metadata.database_type,
                "node_byte_size": metadata.node_byte_size,
                "search_tree_size": metadata.search_tree_size,
            }),
            database["metadata"],
            "{file}"
        );
        for case in database["records"].as_array().unwrap() {
            let record = reader.get(case["ip"].as_str().unwrap()).unwrap();
            let expected = case["record"]
                .as_str()
                .map(|text| serde_json::from_str::<Value>(text).unwrap());
            match (record, expected) {
                (None, None) => {}
                (Some(record), Some(expected)) => {
                    assert!(
                        close(&expected, &normalise(&record)),
                        "{file} {case}: {}",
                        normalise(&record)
                    );
                }
                (record, expected) => panic!("{file} {case}: {record:?} vs {expected:?}"),
            }
        }
    }
}

#[test]
fn every_error_message_matches_the_php_twin() {
    let errors = golden("errors.json");
    let messages = &errors["messages"];
    let path = || Some("/srv/GeoLite2-City.mmdb".to_owned());
    let cases: Vec<(&str, String)> = vec![
        ("latitude", GeolocationError::InvalidLatitude { value: 91.0 }.to_string()),
        ("latitude_fraction", GeolocationError::InvalidLatitude { value: -90.5 }.to_string()),
        ("latitude_nan", GeolocationError::InvalidLatitude { value: f64::NAN }.to_string()),
        ("longitude", GeolocationError::InvalidLongitude { value: -181.5 }.to_string()),
        ("longitude_inf", GeolocationError::InvalidLongitude { value: f64::INFINITY }.to_string()),
        ("unknown_provider", GeolocationError::UnknownProvider { name: "nominatim".into() }.to_string()),
        (
            "unavailable",
            GeolocationError::unavailable(
                "google",
                "cURL error 28: timed out for https://maps.googleapis.com/maps/api/geocode/json?key=S3CR%2FT&address=x",
                &[Some("S3CR/T")],
            )
            .to_string(),
        ),
        (
            "rejected",
            GeolocationError::rejected(
                "google",
                "REQUEST_DENIED: The provided API key S3CR/T is invalid.",
                &[Some("S3CR/T")],
            )
            .to_string(),
        ),
        (
            "rate_limit",
            GeolocationError::RateLimitExceeded { provider: "ipinfo".into(), retry_after_seconds: 3 }.to_string(),
        ),
        ("database_path_unset", GeolocationError::DatabaseUnreadable { path: None }.to_string()),
        ("database_path", GeolocationError::DatabaseUnreadable { path: path() }.to_string()),
        ("database_missing_unset", GeolocationError::DatabaseMissing { path: None }.to_string()),
        ("database_missing", GeolocationError::DatabaseMissing { path: path() }.to_string()),
        ("license_key", GeolocationError::MissingLicenseKey.to_string()),
        ("destination", GeolocationError::MissingDestination.to_string()),
        (
            "download_failed",
            GeolocationError::DownloadFailed {
                reason: redact(
                    "HTTP 401 for https://download.maxmind.com/app/geoip_download?edition_id=GeoLite2-City&license_key=abc123&suffix=tar.gz",
                    &[Some("abc123")],
                ),
            }
            .to_string(),
        ),
        (
            "unpack_failed",
            GeolocationError::UnpackFailed { reason: "The downloaded archive is not valid gzip data.".into() }.to_string(),
        ),
        (
            "no_member",
            GeolocationError::UnpackFailed {
                reason: "No .mmdb file was found inside the [GeoLite2-City] archive.".into(),
            }
            .to_string(),
        ),
        ("metadata", GeolocationError::InvalidDatabase { reason: "metadata marker not found".into() }.to_string()),
        ("truncated", GeolocationError::InvalidDatabase { reason: "unexpected end of file".into() }.to_string()),
        ("malformed", GeolocationError::InvalidDatabase { reason: "unknown data type [13]".into() }.to_string()),
    ];
    for (key, actual) in cases {
        // The Rust twin's console is `laravel`, not `php artisan`.
        let expected = messages[key].as_str().unwrap().replace("php artisan ", "laravel ");
        assert_eq!(actual, expected, "{key}");
    }
    assert_eq!(
        laravel_retry_after(&GeolocationError::RateLimitExceeded {
            provider: "ipinfo".into(),
            retry_after_seconds: 3
        }),
        messages["rate_limit_retry_after"].as_str().unwrap()
    );
    for case in errors["redactions"].as_array().unwrap() {
        let secrets: Vec<Option<&str>> = case["secrets"].as_array().unwrap().iter().map(Value::as_str).collect();
        assert_eq!(
            redact(case["message"].as_str().unwrap(), &secrets),
            case["redacted"].as_str().unwrap(),
            "{case}"
        );
    }
}

fn laravel_retry_after(error: &GeolocationError) -> String {
    use package_toolkit_for_rust_laravel::retry_after::RetryAfter;
    error
        .retry_after_seconds()
        .map_or_default(|seconds| seconds.to_string())
}

#[test]
fn the_coordinates_rule_matches_the_php_twin() {
    let rules = golden("rules.json");
    assert_eq!(rules.as_array().unwrap().len(), 28);
    for case in rules.as_array().unwrap() {
        let value: Value = serde_json::from_str(case["value"].as_str().unwrap()).unwrap();
        let input = InputValue::from(value);
        assert_eq!(
            ValidCoordinates::passes(Some(&input)),
            case["passes"].as_bool().unwrap(),
            "{case}"
        );
    }
    assert!(!ValidCoordinates::passes(None));
}
