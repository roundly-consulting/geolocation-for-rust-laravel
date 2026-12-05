//! The crate-private halves of the PHP goldens: PHP's float strings, the decimal pairs, IP
//! validation and the Routes matrix tiling.

use serde_json::Value;

use crate::php;
use crate::providers::google::tile_size;
use crate::providers::valid_ip;

fn golden(name: &str) -> Value {
    testing_for_rust_laravel::goldens::json(env!("CARGO_MANIFEST_DIR"), &format!("contract/{name}"))
}

fn text<'a>(value: &'a Value, key: &str) -> &'a str {
    value[key].as_str().unwrap()
}

#[test]
fn floats_print_as_php_prints_them() {
    let strings = golden("strings.json");
    let floats = strings["floats"].as_array().unwrap();
    assert_eq!(floats.len(), 27);
    for case in floats {
        let value: f64 = text(case, "input").parse().unwrap();
        assert_eq!(php::float_to_string(value), text(case, "string"), "{case}");
        assert_eq!(php::decimal(value), text(case, "decimal"), "{case}");
        assert_eq!(php::json_float(value), text(case, "json"), "{case}");
    }
    for case in strings["pairs"].as_array().unwrap() {
        let latitude: f64 = text(case, "latitude").parse().unwrap();
        let longitude: f64 = text(case, "longitude").parse().unwrap();
        let pair = format!("{},{}", php::decimal(latitude), php::decimal(longitude));
        assert_eq!(pair, text(case, "pair"));
    }
}

#[test]
fn ips_validate_as_php_validates_them() {
    let strings = golden("strings.json");
    for case in strings["ips"].as_array().unwrap() {
        assert_eq!(valid_ip(text(case, "ip")), case["valid"].as_bool().unwrap(), "{case}");
    }
}

#[test]
fn the_routes_matrix_tiles_as_php_tiles_it() {
    let tiles = golden("tiles.json");
    assert_eq!(tiles.as_array().unwrap().len(), 13);
    for case in tiles.as_array().unwrap() {
        let size = |key: &str| usize::try_from(case[key].as_u64().unwrap()).unwrap();
        let expected = (
            usize::try_from(case["tile"][0].as_u64().unwrap()).unwrap(),
            usize::try_from(case["tile"][1].as_u64().unwrap()).unwrap(),
        );
        assert_eq!(tile_size(size("origins"), size("destinations")), expected, "{case}");
    }
}
