//! The test application.

#![allow(dead_code)]

use geolocation_for_rust_laravel::GeolocationServiceProvider;
use laravel::Application;
use laravel::foundation::ApplicationBuilder;

/// Settings every test starts from: no rate limits (no limiter provider in tests), one attempt.
pub const QUIET: [(&str, &str); 8] = [
    ("GEOLOCATION_IPINFO_RATELIMIT_ENABLED", "false"),
    ("GEOLOCATION_GOOGLE_RATELIMIT_ENABLED", "false"),
    ("GEOLOCATION_IP2LOCATION_RATELIMIT_ENABLED", "false"),
    ("GEOLOCATION_MAXMIND_WEB_RATELIMIT_ENABLED", "false"),
    ("IPINFO_RETRY_TIMES", "0"),
    ("GOOGLE_MAPS_RETRY_TIMES", "0"),
    ("IP2LOCATION_RETRY_TIMES", "0"),
    ("MAXMIND_WEB_RETRY_TIMES", "0"),
];

/// The package's test app builder, quiet.
pub fn configure() -> ApplicationBuilder {
    testing_for_rust_laravel::app::configure(env!("CARGO_MANIFEST_DIR"), GeolocationServiceProvider).with_envs(QUIET)
}

/// The package's test app, quiet.
pub fn create() -> Application {
    configure().create()
}

/// The test app with extra settings.
pub fn create_with(envs: &[(&str, &str)]) -> Application {
    configure()
        .with_envs(envs.iter().map(|(key, value)| ((*key).to_owned(), (*value).to_owned())))
        .create()
}
