//! The host-facing seams: the coordinates rule (translated), the request's location and the
//! `geolocation:locate` command.

mod common;

use geolocation_for_rust_laravel::{RequestLocation, ValidCoordinates};
use laravel::http::Request;
use laravel::http::client;
use laravel::testing::prelude::*;
use laravel::validation::{Rule, Rules};
use package_toolkit_for_rust_laravel::locale;
use serde_json::{Map, json};

async fn where_am_i(request: Request) -> laravel::Result<String> {
    Ok(request
        .location()
        .await?
        .map_or_else(|| "unknown".to_owned(), |location| location.city))
}

fn routed() -> Application {
    common::configure()
        .with_routing(|routing, _| {
            routing.web(|route| {
                route.get("/where", where_am_i);
            });
        })
        .create()
}

#[laravel::test(app = routed)]
async fn a_request_knows_its_client_location(app: Application) -> laravel::Result<()> {
    let http = client::fake()
        .with("api.ip2location.io/*", client::response().status(404).json(json!({})))
        .with(
            "ipinfo.io/*",
            client::response().json(json!({"city": "Brno", "loc": "49.1951,16.6068"})),
        );
    app.get("/where")
        .with_ip([8, 8, 4, 4])
        .await
        .assert_ok()
        .assert_see("Brno");
    http.assert_sent(|request: &client::Request| request.url() == "https://ipinfo.io/8.8.4.4/json");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_request_without_a_peer_has_no_location(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake();
    let bare = Request::from_http(http::Request::default());
    assert_eq!(bare.location().await?, None);
    http.assert_nothing_sent();
    Ok(())
}

async fn validate(value: serde_json::Value) -> Result<(), String> {
    let mut input = Map::new();
    input.insert("point".to_owned(), value);
    Rules::new()
        .field("point", [Rule::custom(ValidCoordinates)])
        .validate(&input)
        .await
        .map_err(|error| format!("{error:?}"))
}

#[laravel::test(app = common::create)]
async fn the_rule_rejects_in_the_current_language(app: Application) -> laravel::Result<()> {
    let _ = &app;
    validate(json!("48.1,17.1")).await.unwrap();
    let english = validate(json!("91,0")).await.unwrap_err();
    assert!(
        english.contains("The point must be a valid latitude/longitude coordinate."),
        "{english}"
    );
    locale::set("sk");
    let slovak = validate(json!({"lat": 0, "lng": 181})).await.unwrap_err();
    assert!(!slovak.contains("must be a valid"), "{slovak}");
    assert!(slovak.contains("point"), "{slovak}");
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_locate_command_prints_a_table_or_json(app: Application) -> laravel::Result<()> {
    let _http = client::fake()
        .with("api.ip2location.io/*", client::response().status(404).json(json!({})))
        .with(
            "ipinfo.io/*",
            client::response()
                .json(json!({"city": "Brno", "country": "CZ", "loc": "49.1951,16.6068", "timezone": "Europe/Prague"})),
        )
        .with(
            "maps.googleapis.com/*",
            client::response().json(json!({"status": "ZERO_RESULTS", "results": []})),
        );
    app.command("geolocation:locate 8.8.8.8")
        .await
        .assert_successful()
        .assert_output_contains("countryIsoCode")
        .assert_output_contains("49.1951");
    let json = app.command("geolocation:locate 8.8.8.8 --json").await;
    json.assert_successful()
        .assert_output_contains("\"timezone\": \"Europe/Prague\"")
        .assert_output_contains("    \"latitude\": 49.1951,");
    app.command("geolocation:locate nowhere --address")
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("Could not resolve a location for [nowhere].");
    Ok(())
}
