//! Geolocation for Laravel Rust.
//!
//! The public API comes in three layers that run the same code:
//!
//! - [`geolocation()`]: the facade stand-in, resolving the [`GeolocationApi`] contract
//!   from the container (a test can swap in [`GeolocationFake`]);
//! - [`GeolocationManager`]: the contract's implementation, for dependency injection;
//! - [`actions`]: the use cases themselves.
//!
//! Register [`GeolocationServiceProvider`] in your application:
//!
//! ```ignore
//! Application::configure().with_providers(|providers| {
//!     providers.add(geolocation_for_rust_laravel::GeolocationServiceProvider);
//! });
//! ```

use laravel::container::Inject;

pub mod actions;
mod config;
mod contract;
mod fake;
mod manager;
mod provider;

pub use config::GeolocationConfig;
pub use contract::GeolocationApi;
pub use fake::GeolocationFake;
pub use manager::GeolocationManager;
pub use provider::GeolocationServiceProvider;

/// The translation namespace: `geolocation::messages.greeting`.
pub const NAMESPACE: &str = "geolocation";

/// The package's API, as registered in the container: the manager, or a fake in tests.
pub async fn geolocation() -> laravel::Result<Inject<dyn GeolocationApi>> {
    laravel::resolve::<dyn GeolocationApi>().await
}
