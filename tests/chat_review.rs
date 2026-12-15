//! Regressions from the claude.ai chat review (2026-12-15).

mod common;

use std::sync::Arc;

use geolocation_for_rust_laravel::{
    BoundingBox, Coordinates, DistanceQuery, DistanceType, GeolocationFake, GeolocationProvider, GeolocationQuery,
    GeolocationType, Location, LocationResolutionFailed, geolocation,
};
use laravel::testing::prelude::*;

/// A provider that answers nothing.
struct Office;

impl GeolocationProvider for Office {}

#[laravel::test(app = common::create)]
async fn f1_the_fake_keeps_the_providers_added_before_it_was_installed(app: Application) -> laravel::Result<()> {
    geolocation().await?.extend("office", Arc::new(Office));

    let fake = GeolocationFake::install(&app).await;
    let api = geolocation().await?;

    assert!(api.is_registered("office"));
    api.using(["office"]).locate_ip("8.8.8.8").await?;
    api.with_token("office", "secret")?.locate_ip("8.8.8.8").await?;
    fake.assert_provider_used("office");
    Ok(())
}

#[test]
fn f2_event_queries_serialize_with_the_php_names() {
    let failed = LocationResolutionFailed {
        query: GeolocationQuery::for_ip("8.8.8.8"),
        provider: None,
        error: None,
    };
    let value = serde_json::to_value(&failed).unwrap();
    assert_eq!(
        value["query"],
        serde_json::json!({"ipAddress": "8.8.8.8", "latitude": null, "longitude": null, "address": null})
    );

    let distance = DistanceQuery::between(
        Coordinates::new(48.0, 17.0).unwrap(),
        Coordinates::new(49.0, 18.0).unwrap(),
        DistanceType::Driving,
    );
    let value = serde_json::to_value(&distance).unwrap();
    let keys: Vec<&String> = value.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        ["fromLatitude", "fromLongitude", "toLatitude", "toLongitude", "type"]
    );
    let back: DistanceQuery = serde_json::from_value(value).unwrap();
    assert_eq!(back, distance);
}

#[test]
fn f3_a_bounding_box_reads_back_what_it_writes() {
    for (latitude, longitude) in [(48.1, 17.1), (0.0, 179.99)] {
        let original = Coordinates::new(latitude, longitude)
            .unwrap()
            .bounding_box(10.0)
            .unwrap();
        let back: BoundingBox = serde_json::from_str(&serde_json::to_string(&original).unwrap()).unwrap();
        assert_eq!(back, original);
    }
    let wrapping = Coordinates::new(0.0, 179.99).unwrap().bounding_box(10.0).unwrap();
    assert!(wrapping.crosses_antimeridian());

    let refused =
        serde_json::from_str::<BoundingBox>(r#"{"minLatitude":-91,"minLongitude":0,"maxLatitude":1,"maxLongitude":1}"#);
    assert!(refused.is_err());
}

#[test]
fn f4_json_floats_break_ties_like_php() {
    let location = Location::new("", "", "", "", 1_781_408_270_006_257.0 + 0.25, 0.0, GeolocationType::Ip);
    assert!(
        location.to_json().contains(r#""latitude":1781408270006257.2,"#),
        "{}",
        location.to_json()
    );
}
