//! Rate limits around the provider requests, retries, the bounded body, the boot check, and
//! secrets kept out of Debug output.

mod common;

use std::time::Duration;

use geolocation_for_rust_laravel::{
    GeolocationApi, GeolocationConfig, GeolocationError, GeolocationServiceProvider, GoogleConfig, IpInfoConfig,
    ProviderSettings, geolocation,
};
use http_client_rate_limits_for_rust_laravel::HttpClientRateLimitsServiceProvider;
use laravel::http::client;
use laravel::testing::prelude::*;
use retry_after_check::retry_after;
use serde_json::json;

mod retry_after_check {
    use geolocation_for_rust_laravel::GeolocationError;
    use package_toolkit_for_rust_laravel::retry_after::RetryAfter;

    pub fn retry_after(error: &GeolocationError) -> Option<u64> {
        error.retry_after_seconds()
    }
}

fn limited() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(HttpClientRateLimitsServiceProvider);
            providers.add(GeolocationServiceProvider);
        })
        .with_envs([
            ("GEOLOCATION_PIPELINE", "ipinfo"),
            ("IPINFO_RETRY_TIMES", "0"),
            ("GEOLOCATION_IPINFO_RATELIMIT", "1"),
            ("GEOLOCATION_IPINFO_RATELIMIT_PER", "minute"),
            ("GEOLOCATION_IPINFO_RATELIMIT_MAX_WAIT", "0"),
            ("GEOLOCATION_IPINFO_RATELIMIT_JITTER", "0"),
        ])
        .create()
}

#[laravel::test(app = limited)]
async fn a_spent_budget_fails_fast_with_a_retry_hint(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake().with("*", client::response().json(json!({"city": "Brno", "loc": "1,1"})));
    let api = geolocation().await?;
    assert!(api.locate_ip("8.8.8.8").await?.is_some());
    let error = api.locate_ip("1.1.1.1").await.unwrap_err();
    let GeolocationError::RateLimitExceeded {
        provider,
        retry_after_seconds,
    } = &error
    else {
        panic!("{error}");
    };
    assert_eq!(provider, "ipinfo");
    assert!((1..=60).contains(retry_after_seconds), "{error}");
    assert_eq!(retry_after(&error), Some(*retry_after_seconds));
    http.assert_sent_count(1);
    Ok(())
}

#[laravel::test]
async fn rate_limits_without_their_provider_stop_the_boot() {
    let app = testing_for_rust_laravel::app::configure(env!("CARGO_MANIFEST_DIR"), GeolocationServiceProvider).create();
    let error = app.boot().await.unwrap_err();
    assert!(
        error.to_string().contains("HttpClientRateLimitsServiceProvider"),
        "{error}"
    );
    common::create().boot().await.unwrap_or_else(|error| panic!("{error}"));
    limited().boot().await.unwrap_or_else(|error| panic!("{error}"));
}

fn retrying() -> Application {
    common::create_with(&[
        ("GEOLOCATION_PIPELINE", "ipinfo"),
        ("IPINFO_RETRY_TIMES", "3"),
        ("IPINFO_RETRY_DELAY_MS", "1"),
    ])
}

#[laravel::test(app = retrying)]
async fn server_errors_and_dropped_connections_are_retried(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake().with(
        "*",
        client::sequence()
            .push(503)
            .push(client::failed_connection())
            .push(client::response().json(json!({"city": "Brno", "loc": "1,1"}))),
    );
    assert_eq!(geolocation().await?.locate_ip("8.8.8.8").await?.unwrap().city, "Brno");
    http.assert_sent_count(3);

    let http = client::fake().with("*", 400);
    assert_eq!(geolocation().await?.locate_ip("8.8.8.8").await?, None);
    http.assert_sent_count(1);
    Ok(())
}

fn ipinfo_only() -> Application {
    common::create_with(&[("GEOLOCATION_PIPELINE", "ipinfo"), ("IPINFO_TOKEN", "SECRET-TOKEN")])
}

#[laravel::test(app = ipinfo_only)]
async fn an_oversized_body_is_refused_not_buffered(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let events = laravel::event::fake();
    let _http = client::fake().with("*", client::response().body(vec![b' '; 5 * 1024 * 1024]));
    assert_eq!(geolocation().await?.locate_ip("8.8.8.8").await?, None);
    events.assert_dispatched_where::<geolocation_for_rust_laravel::LocationResolutionFailed>(|event| {
        event
            .error
            .as_deref()
            .is_some_and(|error| error.contains("larger than 4194304 bytes"))
    });
    Ok(())
}

#[laravel::test(app = ipinfo_only)]
async fn secrets_never_reach_debug_output(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let config = laravel::config();
    let ipinfo = format!("{:?}", config.section::<IpInfoConfig>());
    assert!(!ipinfo.contains("SECRET-TOKEN"), "{ipinfo}");
    let _ = format!(
        "{:?} {:?}",
        config.section::<GeolocationConfig>(),
        config.section::<GoogleConfig>()
    );
    let api = geolocation().await?;
    let scoped = api.with_token("ipinfo", "PER-CALL-SECRET")?.with_config(
        "google",
        ProviderSettings::new().token("OTHER-SECRET").value("region", "sk"),
    )?;
    let debug = format!("{scoped:?} {:?}", scoped.scope().context("ipinfo"));
    assert!(
        !debug.contains("PER-CALL-SECRET") && !debug.contains("OTHER-SECRET"),
        "{debug}"
    );
    assert!(debug.contains("region"), "{debug}");
    Ok(())
}

/// A provider that sends its headers, then stalls mid-body.
async fn stalling_server() -> std::net::SocketAddr {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut request = [0_u8; 4096];
                let _ = socket.read(&mut request).await;
                let head = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: 100\r\n\r\n{";
                let _ = socket.write_all(head.as_bytes()).await;
                tokio::time::sleep(Duration::from_secs(30)).await;
            });
        }
    });
    address
}

#[laravel::test]
async fn the_timeout_covers_the_response_body() -> laravel::Result<()> {
    let address = stalling_server().await;
    let app = common::create_with(&[
        ("GEOLOCATION_PIPELINE", "ipinfo"),
        ("IPINFO_URL", &format!("http://{address}/")),
    ]);
    app.scope(async || {
        let events = laravel::event::fake();
        let started = std::time::Instant::now();
        let api = geolocation().await?;
        let api: &dyn GeolocationApi = &*api;
        assert_eq!(api.with_timeout(1)?.locate_ip("8.8.8.8").await?, None);
        assert!(started.elapsed() < Duration::from_secs(5));
        events.assert_dispatched_where::<geolocation_for_rust_laravel::LocationResolutionFailed>(|event| {
            event
                .error
                .as_deref()
                .is_some_and(|error| error.contains("timed out after 1 seconds"))
        });
        Ok::<(), laravel::Error>(())
    })
    .await
}
