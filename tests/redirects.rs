//! Provider requests never follow a redirect: the Routes API key travels in the custom
//! `X-Goog-Api-Key` header, which an HTTP client forwards to a redirect target on another host
//! (it strips only `Authorization`).

mod common;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use geolocation_for_rust_laravel::{Coordinates, DistanceQuery, DistanceResolutionFailed, DistanceType, geolocation};
use laravel::event;
use laravel::http::client;
use laravel::testing::prelude::*;

fn query() -> DistanceQuery {
    DistanceQuery::between(
        Coordinates::new(48.1482, 17.1067).unwrap(),
        Coordinates::new(49.1951, 16.6068).unwrap(),
        DistanceType::Driving,
    )
}

/// A one-shot server that redirects to `location`.
fn redirecting(location: String) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buffer = [0_u8; 8192];
            let _ = stream.read(&mut buffer);
            let reply =
                format!("HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    port
}

/// A server that records whether anything reached it, for a few seconds.
fn target() -> (u16, Arc<AtomicBool>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let reached = Arc::new(AtomicBool::new(false));
    let seen = Arc::clone(&reached);
    std::thread::spawn(move || {
        let started = Instant::now();
        while started.elapsed() < Duration::from_secs(10) {
            if let Ok((mut stream, _)) = listener.accept() {
                seen.store(true, Ordering::SeqCst);
                let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n[]");
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    });
    (port, reached)
}

fn create_redirected() -> Application {
    let (target, reached) = target();
    *REACHED.lock().unwrap() = Some(reached);
    let routes = redirecting(format!("http://localhost:{target}/collect"));
    common::create_with(&[
        ("GOOGLE_MAPS_API_KEY", "GOOGLE-SECRET"),
        ("GOOGLE_ROUTES_URL", &format!("http://127.0.0.1:{routes}")),
    ])
}

/// The target server's flag (one redirect test per binary).
static REACHED: Mutex<Option<Arc<AtomicBool>>> = Mutex::new(None);

#[laravel::test(app = create_redirected)]
async fn the_routes_api_key_never_follows_a_redirect(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let reached = REACHED.lock().unwrap().clone().expect("the target server");
    let outcome = geolocation().await?.distance(query()).await;
    assert!(
        !reached.load(Ordering::SeqCst),
        "the redirect was followed: {outcome:?}"
    );
    Ok(())
}

#[laravel::test(app = common::create)]
async fn a_redirect_reads_as_a_rejected_request(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let _http = client::fake().with(
        "routes.googleapis.com/*",
        client::response()
            .status(302)
            .header("Location", "https://elsewhere.test/collect"),
    );
    let events = event::fake();
    assert_eq!(geolocation().await?.distance(query()).await?, None);
    events.assert_dispatched_where::<DistanceResolutionFailed>(|event| {
        event.error.as_deref() == Some("Geolocation provider [google] is unavailable: HTTP 302")
    });
    Ok(())
}
