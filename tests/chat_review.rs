//! Regressions from the claude.ai chat review (2026-12-15).

mod common;

use std::sync::Arc;

use geolocation_for_rust_laravel::{
    BoundingBox, Coordinates, DistanceQuery, DistanceType, GeolocationFake, GeolocationProvider,
    GeolocationQuery, GeolocationType, Location, LocationResolutionFailed, geolocation,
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
    assert_eq!(keys, ["fromLatitude", "fromLongitude", "toLatitude", "toLongitude", "type"]);
    let back: DistanceQuery = serde_json::from_value(value).unwrap();
    assert_eq!(back, distance);
}
