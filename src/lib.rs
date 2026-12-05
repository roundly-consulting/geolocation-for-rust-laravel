//! Geolocation for Laravel Rust: IP, address and reverse lookups through a provider pipeline
//! (a local MaxMind database, the MaxMind web service, IP2Location, IPinfo, Google and a
//! configured default), travel distances and distance matrices (Google's Routes API), a lookup
//! cache, and spherical geometry: distances, bearings, midpoints, bounding boxes and polygons.
//!
//! The public API comes in three layers that run the same code:
//!
//! - [`geolocation()`]: the facade stand-in, resolving the [`GeolocationApi`] contract from the
//!   container (a test swaps in [`GeolocationFake`]);
//! - [`GeolocationManager`]: the contract's implementation, for dependency injection;
//! - [`actions`]: the use cases themselves.
//!
//! Register [`GeolocationServiceProvider`] in your application, next to the rate limits
//! provider the bundled HTTP providers pace their requests with:
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(http_client_rate_limits_for_rust_laravel::HttpClientRateLimitsServiceProvider);
//!     providers.add(geolocation_for_rust_laravel::GeolocationServiceProvider);
//! });
//! ```
//!
//! Every wire format (the JSON of a location, a distance, coordinates and a bounding box, the
//! provider requests, the cache keys) is the PHP twin's, byte for byte.

use laravel::container::Inject;

pub mod actions;
mod archive;
mod cache;
mod commands;
mod config;
mod contract;
mod data;
mod enums;
mod error;
mod events;
mod fake;
mod manager;
pub mod maxmind;
mod php;
mod pipeline;
mod provider;
mod providers;
mod redactor;
mod rule;
mod traits;

pub use config::{
    BUNDLED_PROVIDERS, BundledProviders, Degrees, GeolocationConfig, GoogleConfig, Ip2LocationConfig, IpInfoConfig,
    MaxMindDatabaseConfig, MaxMindService, MaxMindWebConfig, ProviderNames, RateLimitSettings,
};
pub use contract::{GeolocationApi, Scoped};
pub use data::{
    BoundingBox, CachedQuery, Coordinates, DatabaseUpdate, Distance, DistanceMatrix, DistanceMatrixQuery,
    DistanceQuery, GeolocationQuery, Location, ProviderContext, ProviderSettings, Scope,
};
pub use enums::{DistanceType, GeolocationType, UnknownValue};
pub use error::GeolocationError;
pub use events::{DistanceResolutionFailed, DistanceResolved, LocationResolutionFailed, LocationResolved};
pub use fake::GeolocationFake;
pub use manager::GeolocationManager;
pub use provider::GeolocationServiceProvider;
pub use providers::GeolocationProvider;
pub use redactor::redact;
pub use rule::ValidCoordinates;
pub use traits::{HasLocation, RequestLocation, within_radius};

// Hosts implement `GeolocationProvider` (`async_trait`) and call `GeolocationType::label()`
// (`Helpers`) without adding the toolkit or the enums crate themselves.
pub use enums_for_rust_laravel::Helpers;
pub use package_toolkit_for_rust_laravel::async_trait;

/// The translation namespace: `geolocation::validation.coordinates`.
pub const NAMESPACE: &str = "geolocation";

/// The package's API, as registered in the container: the manager, or a fake in tests.
///
/// # Errors
///
/// [`NoApplication`](package_toolkit_for_rust_laravel::app::NoApplication) outside a running
/// application (never a panic), or the container's error when the provider isn't registered.
pub async fn geolocation() -> laravel::Result<Inject<dyn GeolocationApi>> {
    package_toolkit_for_rust_laravel::app::resolve::<dyn GeolocationApi>().await
}

#[cfg(test)]
mod golden_tests;
