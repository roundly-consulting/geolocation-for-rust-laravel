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
