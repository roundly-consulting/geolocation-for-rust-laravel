//! The provider golden (`providers.json`): every request the PHP twin's providers send and how
//! they read every answer, replayed over a faked HTTP client.

use laravel::http::client::{self, Request};
use serde_json::{Value, json};

use super::{GeolocationProvider, Google, Ip2Location, IpInfo, MaxMindWeb};
use crate::{
    Coordinates, DistanceQuery, DistanceType, GeolocationError, GeolocationQuery, GeolocationServiceProvider,
    ProviderContext,
};

const HEADERS: [&str; 5] = [
    "accept",
    "authorization",
    "content-type",
    "x-goog-api-key",
    "x-goog-fieldmask",
];

fn env_name(provider: &str, key: &str) -> &'static str {
    match (provider, key) {
        ("ipinfo", "token") => "IPINFO_TOKEN",
        ("ipinfo", "url") => "IPINFO_URL",
        ("ip2location", "key") => "IP2LOCATION_API_KEY",
        ("google", "key") => "GOOGLE_MAPS_API_KEY",
        ("google", "routes_url") => "GOOGLE_ROUTES_URL",
        ("maxmind_web", "enabled") => "MAXMIND_WEB_ENABLED",
        ("maxmind_web", "account_id") => "MAXMIND_ACCOUNT_ID",
        ("maxmind_web", "license_key") => "MAXMIND_LICENSE_KEY",
        ("maxmind_web", "service") => "MAXMIND_WEB_SERVICE",
        ("maxmind_web", "base_url") => "MAXMIND_WEB_URL",
        other => panic!("no setting for {other:?}"),
    }
}

fn envs(config: &Value) -> Vec<(String, String)> {
    let mut envs: Vec<(String, String)> = [
        "GEOLOCATION_IPINFO_RATELIMIT_ENABLED",
        "GEOLOCATION_GOOGLE_RATELIMIT_ENABLED",
        "GEOLOCATION_IP2LOCATION_RATELIMIT_ENABLED",
        "GEOLOCATION_MAXMIND_WEB_RATELIMIT_ENABLED",
    ]
    .into_iter()
    .map(|key| (key.to_owned(), "false".to_owned()))
    .chain(
        [
            "IPINFO_RETRY_TIMES",
            "GOOGLE_MAPS_RETRY_TIMES",
            "IP2LOCATION_RETRY_TIMES",
            "MAXMIND_WEB_RETRY_TIMES",
        ]
        .into_iter()
        .map(|key| (key.to_owned(), "0".to_owned())),
    )
    .collect();
    if let Some(providers) = config.as_object() {
        for (provider, settings) in providers {
            for (key, value) in settings.as_object().unwrap() {
                let value = match value {
                    Value::String(text) => text.clone(),
                    other => other.to_string(),
                };
                envs.push((env_name(provider, key).to_owned(), value));
            }
        }
    }
    envs
}

fn point(pair: &Value) -> Coordinates {
    let half = |index: usize| pair[index].as_str().unwrap().parse::<f64>().unwrap();
    Coordinates::new(half(0), half(1)).unwrap()
}

fn kind(call: &Value) -> DistanceType {
    call["type"].as_str().unwrap().parse().unwrap()
}

fn recorded(request: &Request) -> Value {
    let mut headers = serde_json::Map::new();
    for name in HEADERS {
        if let Some(value) = request.header(name) {
            headers.insert(name.to_owned(), json!(value));
        }
    }
    let method = request.method().as_str().to_owned();
    let body = if method == "GET" {
        Value::Null
    } else {
        json!(String::from_utf8(request.body().to_vec()).unwrap())
    };
    json!({"method": method, "url": request.url(), "headers": headers, "body": body})
}

/// Runs one scenario: `Ok(result JSON)`, or the error.
async fn run(scenario: &Value) -> Result<Option<String>, GeolocationError> {
    let call = &scenario["call"];
    let provider = scenario["provider"].as_str().unwrap();
    let context = ProviderContext::named(provider);
    let bundled: Box<dyn GeolocationProvider> = match provider {
        "ipinfo" => Box::new(IpInfo),
        "ip2location" => Box::new(Ip2Location),
        "maxmind_web" => Box::new(MaxMindWeb),
        _ => Box::new(Google),
    };
    match call["kind"].as_str().unwrap() {
        "locate" => {
            let text = |key: &str| call.get(key).and_then(Value::as_str).map(str::to_owned);
            let number = |key: &str| text(key).map(|value| value.parse::<f64>().unwrap());
            let query = GeolocationQuery {
                ip_address: text("ip"),
                latitude: number("latitude"),
                longitude: number("longitude"),
                address: text("address"),
            };
            Ok(bundled
                .locate(&query, &context)
                .await?
                .map(|location| location.to_json()))
        }
        "distance" => {
            let query = DistanceQuery::between(point(&call["from"]), point(&call["to"]), kind(call));
            Ok(bundled
                .distance(&query, &context)
                .await?
                .map(|distance| distance.to_json()))
        }
        _ => {
            let points = |key: &str| call[key].as_array().unwrap().iter().map(point).collect::<Vec<_>>();
            let matrix = bundled
                .distance_matrix(&points("origins"), &points("destinations"), kind(call), &context)
                .await?;
            Ok(matrix.map(|matrix| {
                let rows: Vec<Vec<Value>> = matrix
                    .rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .map(|cell| cell.as_ref().map_or(Value::Null, crate::Distance::to_value))
                            .collect()
                    })
                    .collect();
                serde_json::to_string(&rows).unwrap()
            }))
        }
    }
}

#[laravel::test]
async fn every_provider_scenario_matches_the_php_twin() -> laravel::Result<()> {
    let scenarios = testing_for_rust_laravel::goldens::json(env!("CARGO_MANIFEST_DIR"), "contract/providers.json");
    assert_eq!(scenarios.as_array().unwrap().len(), 54);
    for scenario in scenarios.as_array().unwrap() {
        let name = scenario["name"].as_str().unwrap();
        let app = testing_for_rust_laravel::app::configure(env!("CARGO_MANIFEST_DIR"), GeolocationServiceProvider)
            .with_envs(envs(&scenario["config"]))
            .create();
        let responses = scenario["responses"].as_array().unwrap();
        let connection = responses.iter().any(|response| response == "connection");
        app.scope(async || {
            let mut sequence = client::sequence();
            for response in responses {
                sequence = if response == "connection" {
                    sequence.push(client::failed_connection())
                } else {
                    let status = u16::try_from(response.get("status").and_then(Value::as_u64).unwrap_or(200)).unwrap();
                    let reply = client::response()
                        .status(status)
                        .header("Content-Type", "application/json");
                    sequence.push(match &response["body"] {
                        Value::String(text) => reply.body(text.clone()),
                        body => reply.json(body.clone()),
                    })
                };
            }
            let http = client::fake().with("*", sequence);
            let outcome = run(scenario).await;

            // PHP's fake records no request that failed to connect.
            if !connection {
                let sent: Vec<Value> = http.sent().iter().map(recorded).collect();
                assert_eq!(Value::Array(sent), scenario["requests"], "[{name}] requests");
            }
            match outcome {
                Ok(result) => {
                    assert!(scenario.get("unavailable").is_none(), "[{name}] expected unavailable");
                    assert!(scenario.get("malformed").is_none(), "[{name}] expected malformed");
                    let expected = scenario["result"].as_str().map(str::to_owned);
                    match (&result, &expected) {
                        // The matrix rows compare as JSON (PHP escapes slashes, serde doesn't).
                        (Some(actual), Some(golden)) if scenario["call"]["kind"] == "matrix" => assert_eq!(
                            serde_json::from_str::<Value>(actual).unwrap(),
                            serde_json::from_str::<Value>(golden).unwrap(),
                            "[{name}] result"
                        ),
                        _ => assert_eq!(result, expected, "[{name}] result"),
                    }
                }
                Err(GeolocationError::MalformedResponse { .. }) => {
                    assert_eq!(scenario["malformed"], json!(true), "[{name}] malformed");
                }
                Err(error @ GeolocationError::ProviderUnavailable { .. }) => {
                    let golden = scenario["unavailable"]
                        .as_str()
                        .unwrap_or_else(|| panic!("[{name}] {error}"));
                    let message = error.to_string();
                    if connection {
                        // The connection error's own text is the client's, not cURL's: the
                        // prefix is the twin's, and no secret leaks.
                        let prefix = golden.split_once(": cURL").unwrap().0;
                        assert!(message.starts_with(prefix), "[{name}] {message}");
                        for secret in ["ipinfo-token", "ip2-key", "GOOGLE-SECRET"] {
                            assert!(!message.contains(secret), "[{name}] leaks: {message}");
                        }
                    } else {
                        assert_eq!(message, golden, "[{name}] unavailable");
                    }
                }
                Err(other) => panic!("[{name}] unexpected error: {other}"),
            }
            Ok::<(), laravel::Error>(())
        })
        .await?;
    }
    Ok(())
}
