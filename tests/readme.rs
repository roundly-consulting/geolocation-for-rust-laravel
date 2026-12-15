//! The README's usage example, run as written.

use geolocation_for_rust_laravel::{
    Coordinates, DistanceType, GeolocationFake, GeolocationServiceProvider, geolocation,
};
use http_client_rate_limits_for_rust_laravel::HttpClientRateLimitsServiceProvider;
use laravel::http::client;
use laravel::testing::prelude::*;
use serde_json::json;

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(HttpClientRateLimitsServiceProvider);
            providers.add(GeolocationServiceProvider);
        })
        .with_envs([("GOOGLE_MAPS_API_KEY", "key")])
        .create()
}

#[laravel::test(app = create)]
async fn the_readme_example_works(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let _http = client::fake()
        .with(
            "api.ip2location.io/*",
            client::response().json(json!({
                "city_name": "Mountain View", "region_name": "California", "country_code": "US",
                "latitude": 37.38605, "longitude": -122.08385
            })),
        )
        .with(
            "routes.googleapis.com/*",
            client::response().json(json!([{
                "originIndex": 0, "destinationIndex": 0, "distanceMeters": 79_000, "duration": "3600s",
                "condition": "ROUTE_EXISTS"
            }])),
        );

    let api = geolocation().await?;
    let location = api.locate_ip("8.8.8.8").await?.unwrap();
    assert_eq!(location.human_readable, "Mountain View, California US");
    assert_eq!((location.latitude, location.longitude), (37.38605, -122.08385));

    let bratislava = Coordinates::new(48.1486, 17.1077)?;
    let vienna = Coordinates::new(48.2082, 16.3738)?;
    let meters = bratislava.distance_to(&vienna);
    assert_eq!(meters.round(), 54_818.0);

    let drive = api
        .distance_between(bratislava, vienna, DistanceType::Driving)
        .await?
        .unwrap();
    assert_eq!(drive.distance_in_meters, 79_000);
    Ok(())
}

#[laravel::test(app = create)]
async fn the_readme_fake_works(app: Application) -> laravel::Result<()> {
    let fake = GeolocationFake::install(&app).await;
    geolocation().await?.locate_ip("8.8.8.8").await?;
    fake.assert_located("8.8.8.8");
    Ok(())
}
