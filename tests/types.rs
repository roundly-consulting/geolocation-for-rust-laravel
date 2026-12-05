//! The enums and error helpers.

mod common;

use enums_for_rust_laravel::Helpers;
use geolocation_for_rust_laravel::{DistanceType, GeolocationError, GeolocationType, UnknownValue};
use laravel::testing::prelude::*;
use package_toolkit_for_rust_laravel::retry_after::RetryAfter;

#[test]
fn the_enums_read_and_write_the_php_values() {
    for kind in [DistanceType::Walking, DistanceType::Driving] {
        assert_eq!(kind.to_string().parse::<DistanceType>(), Ok(kind));
    }
    assert_eq!(DistanceType::default(), DistanceType::Driving);
    assert_eq!("walking".parse::<DistanceType>(), Err(UnknownValue("walking".into())));
    for kind in [
        GeolocationType::Default,
        GeolocationType::Ip,
        GeolocationType::Geolocation,
    ] {
        assert_eq!(kind.to_string().parse::<GeolocationType>(), Ok(kind));
    }
    assert_eq!(GeolocationType::Ip.as_str(), "IP");
    let error = "Ip".parse::<GeolocationType>().unwrap_err();
    assert_eq!(error.to_string(), "[Ip] is not a known value.");
    assert_eq!(serde_json::to_string(&GeolocationType::Ip).unwrap(), r#""IP""#);
}

#[laravel::test(app = common::create)]
// `laravel::test` runs async fns only.
#[allow(clippy::unused_async)]
async fn the_location_type_labels_follow_the_php_twin(app: Application) -> laravel::Result<()> {
    let _ = &app;
    assert_eq!(GeolocationType::Ip.label(), "IP");
    assert_eq!(GeolocationType::Geolocation.label(), "Geolocation");
    assert_eq!(GeolocationType::labels(), ["Default", "IP", "Geolocation"]);
    assert_eq!(DistanceType::Walking.label(), "Walking");
    Ok(())
}

#[test]
fn the_error_helpers_classify_errors() {
    let unavailable = GeolocationError::unavailable("ipinfo", "down for https://x.test/?token=abc", &[None]);
    assert!(unavailable.is_unavailable());
    assert_eq!(
        unavailable.to_string(),
        "Geolocation provider [ipinfo] is unavailable: down for https://x.test/?token=[redacted]"
    );
    assert!(!unavailable.is_update_failure());
    assert_eq!(unavailable.retry_after(), None);
    let malformed = GeolocationError::malformed("google", "no geometry");
    assert_eq!(
        malformed.to_string(),
        "Geolocation provider [google] sent a malformed answer: no geometry"
    );
    assert!(!malformed.is_unavailable());
    for failure in [
        GeolocationError::MissingLicenseKey,
        GeolocationError::MissingDestination,
        GeolocationError::DownloadFailed { reason: "x".into() },
        GeolocationError::UnpackFailed { reason: "x".into() },
    ] {
        assert!(failure.is_update_failure(), "{failure}");
    }
    let limited = GeolocationError::RateLimitExceeded {
        provider: "google".into(),
        retry_after_seconds: 2,
    };
    assert_eq!(limited.retry_after_seconds(), Some(2));
    let framework = GeolocationError::from(laravel::Error::msg("cache down"));
    assert_eq!(framework.to_string(), "cache down");
    assert_eq!(
        GeolocationError::NoApplication.to_string(),
        "Geolocation needs a running Laravel application: call it from a request, job or command."
    );
}

#[test]
fn a_junk_setting_stops_the_build() {
    for (key, value) in [
        ("GEOLOCATION_PROVIDERS", "ipinfo,nominatim"),
        ("GEOLOCATION_DEFAULT_LATITUDE", "91"),
        ("GEOLOCATION_DEFAULT_LONGITUDE", "x"),
        ("GEOLOCATION_TIMEOUT", "0"),
        ("GEOLOCATION_CACHE_TTL", "0"),
        ("MAXMIND_WEB_SERVICE", "bogus"),
        ("GEOLOCATION_IPINFO_RATELIMIT_PER", "fortnight"),
    ] {
        let built = std::panic::catch_unwind(|| common::create_with(&[(key, value)]));
        assert!(built.is_err(), "{key}={value} built");
    }
}

fn configured() -> Application {
    common::create_with(&[
        ("GEOLOCATION_PIPELINE", " ipinfo , google ,"),
        ("GEOLOCATION_PROVIDERS", "ipinfo,google"),
        ("MAXMIND_WEB_SERVICE", "insights"),
        ("GEOLOCATION_DEFAULT_LATITUDE", "-90"),
    ])
}

#[laravel::test(app = configured)]
// `laravel::test` runs async fns only.
#[allow(clippy::unused_async)]
async fn settings_read_as_the_php_twin_reads_them(app: Application) -> laravel::Result<()> {
    use geolocation_for_rust_laravel::{GeolocationConfig, MaxMindDatabaseConfig, MaxMindService, MaxMindWebConfig};
    let _ = &app;
    let config = GeolocationConfig::current();
    assert_eq!(config.pipeline.names(), ["ipinfo", "google"]);
    assert_eq!(config.pipeline.to_string(), "ipinfo,google");
    assert!(config.providers.contains("google") && !config.providers.contains("default"));
    assert_eq!(config.timeout_seconds(), 5);
    assert_eq!(config.default_latitude.get(), -90.0);
    assert_eq!(MaxMindWebConfig::current().service, MaxMindService::Insights);
    let path = MaxMindDatabaseConfig::current().database_path();
    assert!(path.ends_with("storage/app/geolocation/GeoLite2-City.mmdb"), "{path}");
    Ok(())
}
