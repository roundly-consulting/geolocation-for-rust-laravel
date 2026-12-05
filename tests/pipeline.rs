//! The provider pipeline: fallback, pinning, overrides, extensions, events, the cache and the
//! distance APIs, over a faked HTTP client.

mod common;

use std::sync::Arc;

use geolocation_for_rust_laravel::{
    CachedQuery, Coordinates, DistanceMatrixQuery, DistanceQuery, DistanceResolutionFailed, DistanceResolved,
    DistanceType, GeolocationApi, GeolocationError, GeolocationManager, GeolocationProvider, GeolocationQuery,
    GeolocationType, Location, LocationResolutionFailed, LocationResolved, ProviderContext, ProviderSettings,
    geolocation,
};
use laravel::event;
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;
use package_toolkit_for_rust_laravel::async_trait;
use serde_json::json;

fn ip2location_body() -> serde_json::Value {
    json!({
        "ip": "8.8.8.8", "country_code": "US", "region_name": "California", "city_name": "Mountain View",
        "latitude": 37.38605, "longitude": -122.08385, "zip_code": "94035", "time_zone": "-07:00"
    })
}

fn ipinfo_body() -> serde_json::Value {
    json!({"city": "Brno", "region": "South Moravian", "country": "CZ", "loc": "49.1951,16.6068"})
}

fn routes_body() -> serde_json::Value {
    json!([{
        "originIndex": 0, "destinationIndex": 0, "distanceMeters": 133_000, "duration": "5400s",
        "condition": "ROUTE_EXISTS",
        "localizedValues": {"distance": {"text": "133 km"}, "duration": {"text": "1 hour 30 mins"}}
    }])
}

fn bratislava() -> Coordinates {
    Coordinates::new(48.1482, 17.1067).unwrap()
}

fn brno() -> Coordinates {
    Coordinates::new(49.1951, 16.6068).unwrap()
}

#[laravel::test(app = common::create)]
async fn an_unavailable_provider_falls_through_to_the_next(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let http = client::fake()
        .with("api.ip2location.io/*", client::failed_connection())
        .with("ipinfo.io/*", client::response().json(ipinfo_body()));
    let location = geolocation().await?.locate_ip("8.8.8.8").await?.unwrap();
    assert_eq!(location.city, "Brno");
    assert_eq!(location.kind, GeolocationType::Ip);
    http.assert_sent_count(2);
    events.assert_dispatched_where::<LocationResolved>(|event| {
        event.provider == "ipinfo" && event.location.city == "Brno"
    });
    events.assert_not_dispatched::<LocationResolutionFailed>();
    Ok(())
}

#[laravel::test(app = common::create)]
async fn nobody_answering_is_a_miss_naming_the_last_unavailable_provider(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let _http = client::fake()
        .with("api.ip2location.io/*", client::response().status(404).json(json!({})))
        .with("ipinfo.io/*", client::failed_connection());
    assert_eq!(geolocation().await?.locate_ip("8.8.8.8").await?, None);
    events.assert_dispatched_where::<LocationResolutionFailed>(|event| {
        event.provider.as_deref() == Some("ipinfo")
            && event
                .error
                .as_deref()
                .is_some_and(|error| error.starts_with("Geolocation provider [ipinfo] is unavailable"))
    });
    Ok(())
}

fn with_default() -> Application {
    common::create_with(&[
        ("GEOLOCATION_DEFAULT_HUMAN_READABLE", "Office"),
        ("GEOLOCATION_DEFAULT_COUNTRY_ISO_CODE", "SK"),
        ("GEOLOCATION_DEFAULT_LATITUDE", "48.1"),
        ("GEOLOCATION_DEFAULT_LONGITUDE", "17.1"),
        ("GEOLOCATION_CACHE", "true"),
    ])
}

#[laravel::test(app = with_default)]
async fn the_configured_default_answers_last_and_is_never_cached(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake().with("*", client::response().status(404).json(json!({})));
    let api = geolocation().await?;
    let location = api.locate_ip("10.0.0.1").await?.unwrap();
    assert_eq!(location.kind, GeolocationType::Default);
    assert_eq!(location.human_readable, "Office");
    api.locate_ip("10.0.0.1").await?;
    // Two lookups, each asking ip2location and ipinfo: the fallback wasn't cached.
    http.assert_sent_count(4);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_malformed_answer_stops_the_pipeline(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let _http = client::fake()
        .with("api.ip2location.io/*", client::response().status(404).json(json!({})))
        .with(
            "ipinfo.io/*",
            client::response().json(json!({"city": ["array"], "loc": "1,1"})),
        );
    let error = geolocation().await?.locate_ip("8.8.8.8").await.unwrap_err();
    assert!(matches!(error, GeolocationError::MalformedResponse { .. }), "{error}");
    events.assert_dispatched_where::<LocationResolutionFailed>(|event| event.provider.as_deref() == Some("ipinfo"));
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_pinned_provider_is_the_only_one_asked(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake()
        .with("api.ip2location.io/*", client::response().json(ip2location_body()))
        .with("ipinfo.io/*", client::response().json(ipinfo_body()));
    let api = geolocation().await?;
    let location = api.provider("ipinfo").locate_ip("8.8.8.8").await?.unwrap();
    assert_eq!(location.city, "Brno");
    http.assert_sent_count(1);
    let error = api.using(["nominatim"]).locate_ip("8.8.8.8").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "No geolocation provider is registered under the name [nominatim]."
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn overrides_reach_the_provider(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake().with("*", client::response().json(ipinfo_body()));
    let api = geolocation().await?;
    api.provider("ipinfo")
        .with_token("ipinfo", "per-call")?
        .with_timeout(2)?
        .locate_ip("8.8.8.8")
        .await?;
    http.assert_sent(|request: &Request| request.header("authorization") == Some("Bearer per-call"));
    let error = api.with_timeout(0).unwrap_err();
    assert!(matches!(error, GeolocationError::InvalidConfiguration(_)), "{error}");
    let settings = ProviderSettings::new().token("from-config").timeout(1);
    api.with_config("ipinfo", settings)?
        .provider("ipinfo")
        .locate_ip("1.1.1.1")
        .await?;
    http.assert_sent(|request: &Request| request.header("authorization") == Some("Bearer from-config"));
    Ok(())
}

/// A host provider that knows one office IP.
struct Office;

#[async_trait]
impl GeolocationProvider for Office {
    async fn locate(
        &self,
        query: &GeolocationQuery,
        context: &ProviderContext,
    ) -> Result<Option<Location>, GeolocationError> {
        Ok((query.ip_address.as_deref() == Some("10.0.0.1")).then(|| {
            Location::new(context.name(), "", "Bratislava", "SK", 48.1, 17.1, GeolocationType::Ip)
                .postal_code(context.value("postal").unwrap_or_default())
        }))
    }
}

fn office_first() -> Application {
    common::create_with(&[("GEOLOCATION_PIPELINE", "office,ipinfo")])
}

#[laravel::test(app = office_first)]
async fn an_extension_joins_the_pipeline(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake().with("*", client::response().json(ipinfo_body()));
    let api = geolocation().await?;
    assert!(!api.is_registered("office"));
    let error = api.locate_ip("10.0.0.1").await.unwrap_err();
    assert!(matches!(error, GeolocationError::UnknownProvider { .. }), "{error}");
    api.extend("office", Arc::new(Office));
    assert!(api.is_registered("office"));
    assert!(api.is_registered("ipinfo"));
    let location = api
        .with_config("office", ProviderSettings::new().value("postal", "811 01"))?
        .locate_ip("10.0.0.1")
        .await?
        .unwrap();
    assert_eq!(
        (location.human_readable.as_str(), location.postal_code.as_str()),
        ("office", "811 01")
    );
    http.assert_nothing_sent();
    assert_eq!(api.locate_ip("8.8.8.8").await?.unwrap().city, "Brno");
    Ok(())
}

fn trimmed() -> Application {
    common::create_with(&[
        ("GEOLOCATION_PROVIDERS", "ipinfo"),
        ("GEOLOCATION_PIPELINE", "ip2location,ipinfo"),
    ])
}

#[laravel::test(app = trimmed)]
async fn a_dropped_bundled_provider_is_skipped(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake().with("*", client::response().json(ipinfo_body()));
    let api = geolocation().await?;
    assert!(!api.is_registered("ip2location"));
    api.locate_ip("8.8.8.8").await?;
    http.assert_sent_count(1);
    http.assert_sent(|request: &Request| request.url().starts_with("https://ipinfo.io/"));
    Ok(())
}

fn cached() -> Application {
    common::create_with(&[("GEOLOCATION_CACHE", "true"), ("GEOLOCATION_PIPELINE", "ipinfo,google")])
}

#[laravel::test(app = cached)]
async fn lookups_and_distances_are_cached_until_forgotten_or_flushed(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake()
        .with("ipinfo.io/*", client::response().json(ipinfo_body()))
        .with("routes.googleapis.com/*", client::response().json(routes_body()));
    let api = geolocation().await?;
    api.locate_ip("8.8.8.8").await?;
    api.locate_ip("8.8.8.8").await?;
    http.assert_sent_count(1);

    assert!(api.forget(GeolocationQuery::for_ip("8.8.8.8").into()).await?);
    assert!(!api.forget(GeolocationQuery::for_ip("8.8.8.8").into()).await?);
    api.locate_ip("8.8.8.8").await?;
    http.assert_sent_count(2);

    // A scoped call bypasses the cache: its overrides may change the answer.
    api.provider("ipinfo").locate_ip("8.8.8.8").await?;
    http.assert_sent_count(3);

    let query = DistanceQuery::between(bratislava(), brno(), DistanceType::Driving);
    api.distance(query.clone()).await?;
    api.distance(query.clone()).await?;
    http.assert_sent_count(4);
    assert!(api.forget(CachedQuery::from(query.clone())).await?);

    api.flush_cache().await?;
    api.locate_ip("8.8.8.8").await?;
    api.distance(query).await?;
    http.assert_sent_count(6);
    Ok(())
}

fn google() -> Application {
    common::create_with(&[
        ("GEOLOCATION_PIPELINE", "google"),
        ("GOOGLE_MAPS_API_KEY", "GOOGLE-SECRET"),
    ])
}

#[laravel::test(app = google)]
async fn distances_and_matrices_come_from_the_routes_api(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let http = client::fake().with("*", client::response().json(routes_body()));
    let api = geolocation().await?;
    let distance = api
        .distance_between(bratislava(), brno(), DistanceType::Driving)
        .await?
        .unwrap();
    assert_eq!(
        (distance.distance_in_meters, distance.duration_in_seconds),
        (133_000, 5400)
    );
    events.assert_dispatched_where::<DistanceResolved>(|event| event.provider == "google");
    http.assert_sent(|request: &Request| request.header("x-goog-api-key") == Some("GOOGLE-SECRET"));

    let matrix = api
        .distance_matrix(DistanceMatrixQuery::new(
            vec![bratislava()],
            vec![brno(), bratislava()],
            DistanceType::Walking,
        ))
        .await?;
    assert_eq!(matrix.get(0, 0).unwrap().human_readable_distance, "133 km");
    assert_eq!(matrix.get(0, 1), None);
    assert_eq!(matrix.get(3, 3), None);
    Ok(())
}

#[laravel::test(app = google)]
async fn a_rejected_distance_is_a_miss(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let _http = client::fake().with(
        "*",
        client::response()
            .status(403)
            .json(json!({"error": {"status": "PERMISSION_DENIED", "message": "no"}})),
    );
    let api = geolocation().await?;
    assert_eq!(
        api.distance_between(bratislava(), brno(), DistanceType::Driving)
            .await?,
        None
    );
    events.assert_dispatched_where::<DistanceResolutionFailed>(|event| {
        event.provider.as_deref() == Some("google")
            && event.error.as_deref() == Some("Geolocation provider [google] is unavailable: PERMISSION_DENIED: no")
    });
    Ok(())
}

fn quiet_events() -> Application {
    common::create_with(&[("GEOLOCATION_EVENTS", "false")])
}

#[laravel::test(app = quiet_events)]
async fn events_can_be_turned_off(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = event::fake();
    let _http = client::fake().with("*", client::response().json(ipinfo_body()));
    geolocation().await?.locate_ip("8.8.8.8").await?;
    events.assert_nothing_dispatched();
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_batch_locates_each_ip_once_and_keeps_failures_apart(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake()
        .with("api.ip2location.io/*", client::response().status(404).json(json!({})))
        .with("ipinfo.io/8.8.8.8/*", client::response().json(ipinfo_body()))
        .with("ipinfo.io/*", client::response().json(json!({"city": ["array"]})));
    let results = geolocation()
        .await?
        .batch(vec!["8.8.8.8".into(), "1.1.1.1".into(), "8.8.8.8".into()])
        .await?;
    assert_eq!(results.len(), 2);
    assert_eq!(results[0].0, "8.8.8.8");
    assert!(results[0].1.is_some());
    assert_eq!(results[1], ("1.1.1.1".to_owned(), None));
    http.assert_sent_count(4);
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_reverse_lookup_and_an_address_lookup_reach_google(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake().with(
        "*",
        client::response().json(json!({"status": "OK", "results": [{
            "formatted_address": "Brno", "address_components": [], "geometry": {"location": {"lat": 49.1951, "lng": 16.6068}}
        }]})),
    );
    let api = geolocation().await?;
    let location = api.locate_address("Brno").await?.unwrap();
    assert_eq!(location.kind, GeolocationType::Geolocation);
    api.locate_coordinates(brno()).await?.unwrap();
    http.assert_sent(|request: &Request| request.url().contains("address=Brno"));
    http.assert_sent(|request: &Request| request.url().contains("latlng=49.1951%2C16.6068"));
    Ok(())
}

#[tokio::test]
async fn outside_an_application_the_api_fails_instead_of_panicking() {
    let manager = GeolocationManager::new();
    let error = manager.locate_ip("8.8.8.8").await.unwrap_err();
    assert!(matches!(error, GeolocationError::NoApplication), "{error}");
    let error = manager.flush_cache().await.unwrap_err();
    assert!(matches!(error, GeolocationError::NoApplication), "{error}");
}
