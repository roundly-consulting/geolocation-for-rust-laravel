//! The fake: seeded answers, recorded calls and the PHP twin's assertion messages.

mod common;

use std::sync::Arc;

use geolocation_for_rust_laravel::{
    CachedQuery, Coordinates, DatabaseUpdate, Distance, DistanceMatrixQuery, DistanceQuery, DistanceType,
    GeolocationApi, GeolocationError, GeolocationFake, GeolocationProvider, GeolocationQuery, GeolocationType,
    Location, geolocation,
};
use laravel::testing::prelude::*;

fn city(name: &str) -> Location {
    Location::new(name, "", name, "SK", 48.1, 17.1, GeolocationType::Ip)
}

fn point(latitude: f64, longitude: f64) -> Coordinates {
    Coordinates::new(latitude, longitude).unwrap()
}

#[laravel::test(app = common::create)]
async fn the_fake_answers_from_seeds_and_records_lookups(app: Application) -> laravel::Result<()> {
    let fake = Arc::new(
        GeolocationFake::new()
            .seed("8.8.8.8", city("Mountain View"))
            .seed("Hlavná 1", city("Žilina"))
            .seed("48.1,0.00001", city("Point"))
            .seed_default(Some(city("Anywhere"))),
    );
    app.swap_as(Arc::clone(&fake) as Arc<dyn GeolocationApi>);
    fake.assert_nothing_located();
    let api = geolocation().await?;
    assert_eq!(api.locate_ip("8.8.8.8").await?.unwrap().city, "Mountain View");
    assert_eq!(api.locate_address("Hlavná 1").await?.unwrap().city, "Žilina");
    assert_eq!(api.locate_coordinates(point(48.1, 1e-5)).await?.unwrap().city, "Point");
    assert_eq!(api.locate_ip("1.1.1.1").await?.unwrap().city, "Anywhere");
    assert_eq!(api.locate(GeolocationQuery::default()).await?.unwrap().city, "Anywhere");
    fake.assert_located("8.8.8.8");
    fake.assert_located("48.1,0.00001");
    Ok(())
}

/// A provider that answers nothing.
struct Nominatim;

impl GeolocationProvider for Nominatim {}

#[laravel::test(app = common::create)]
async fn the_fake_records_pinned_providers(app: Application) -> laravel::Result<()> {
    let fake = GeolocationFake::install(&app).await;
    let api = geolocation().await?;
    api.provider("ipinfo").locate_ip("8.8.8.8").await?;
    fake.assert_provider_used("ipinfo");
    fake.assert_provider_not_used("google");
    let error = api.using(["nominatim"]).locate_ip("8.8.8.8").await.unwrap_err();
    assert!(matches!(error, GeolocationError::UnknownProvider { .. }));

    api.extend("nominatim", Arc::new(Nominatim));
    api.using(["nominatim"])
        .distance_between(point(0.0, 0.0), point(1.0, 1.0), DistanceType::Walking)
        .await?;
    fake.assert_provider_used("nominatim");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_fake_records_distances_updates_and_cache_calls(app: Application) -> laravel::Result<()> {
    let distance = Distance {
        human_readable_distance: "1 km".into(),
        distance_in_meters: 1000,
        human_readable_duration: "1 min".into(),
        duration_in_seconds: 60,
        kind: DistanceType::Walking,
    };
    let fake = Arc::new(GeolocationFake::new().seed_distance(Some(distance.clone())));
    app.swap_as(Arc::clone(&fake) as Arc<dyn GeolocationApi>);
    let api = geolocation().await?;
    fake.assert_no_distance_requested();
    fake.assert_database_not_updated();
    fake.assert_nothing_forgotten();
    fake.assert_cache_not_flushed();

    let answer = api
        .distance_between(point(1.0, 2.0), point(3.0, 4.0), DistanceType::Walking)
        .await?;
    assert_eq!(answer, Some(distance));
    fake.assert_distance_requested(None, None, None);
    fake.assert_distance_requested(
        Some(point(1.0, 2.0)),
        Some(point(3.0, 4.0)),
        Some(DistanceType::Walking),
    );
    let matrix = api
        .distance_matrix(DistanceMatrixQuery::new(
            vec![point(0.0, 0.0)],
            vec![point(1.0, 1.0)],
            DistanceType::Driving,
        ))
        .await?;
    assert_eq!(matrix.rows.len(), 0);

    assert_eq!(
        api.update_database(DatabaseUpdate::new().edition("GeoIP2-City").path("/tmp/x.mmdb"))
            .await?,
        "/tmp/x.mmdb"
    );
    fake.assert_database_updated(None);
    fake.assert_database_updated(Some("GeoIP2-City"));

    let query = DistanceQuery::between(point(1.0, 2.0), point(3.0, 4.0), DistanceType::Walking);
    assert!(api.forget(CachedQuery::from(query.clone())).await?);
    fake.assert_forgotten(&CachedQuery::from(query));
    api.flush_cache().await?;
    fake.assert_cache_flushed();
    Ok(())
}

#[test]
fn the_fake_fails_with_the_php_messages() {
    let fake = GeolocationFake::new();
    let message = |check: &dyn Fn(&GeolocationFake)| {
        let error = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(&fake))).unwrap_err();
        error
            .downcast_ref::<String>()
            .cloned()
            .or_else(|| error.downcast_ref::<&str>().map(|text| (*text).to_owned()))
            .unwrap()
    };
    assert_eq!(
        message(&|fake| fake.assert_located("8.8.8.8")),
        "Failed asserting that [8.8.8.8] was located."
    );
    assert_eq!(
        message(&|fake| fake.assert_provider_used("ipinfo")),
        "Failed asserting that provider [ipinfo] was used."
    );
    assert_eq!(
        message(&|fake| fake.assert_distance_requested(None, None, None)),
        "Failed asserting that a distance was requested."
    );
    assert_eq!(
        message(&|fake| fake.assert_distance_requested(None, None, Some(DistanceType::Driving))),
        "Failed asserting that a matching distance was requested."
    );
    assert_eq!(
        message(&|fake| fake.assert_database_updated(None)),
        "Failed asserting that the MaxMind database was updated."
    );
    assert_eq!(
        message(&|fake| fake.assert_database_updated(Some("GeoLite2-City"))),
        "Failed asserting that the MaxMind database [GeoLite2-City] was updated."
    );
    let query = CachedQuery::from(GeolocationQuery::for_ip("8.8.8.8"));
    assert_eq!(
        message(&|fake| fake.assert_forgotten(&query)),
        "Failed asserting that the query was forgotten."
    );
    assert_eq!(
        message(&|fake| fake.assert_cache_flushed()),
        "Failed asserting that the geolocation cache was flushed."
    );
}

#[tokio::test]
async fn outside_an_application_the_api_is_an_error_not_a_panic() {
    let error = geolocation().await.err().unwrap_or_else(|| panic!("resolved"));
    assert!(
        error.to_string().contains("needs a running Laravel Rust application"),
        "{error}"
    );
}
