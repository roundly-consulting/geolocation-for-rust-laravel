//! The use cases, one struct each. The manager runs every one of them, so a call through
//! [`geolocation()`](crate::geolocation), the [`GeolocationManager`](crate::GeolocationManager) or
//! an action runs the same code.

mod build_distance_matrix;
mod flush_cache;
mod forget_cached;
mod locate;
mod measure_distance;
mod update_database;

pub use build_distance_matrix::BuildDistanceMatrix;
pub use flush_cache::FlushCache;
pub use forget_cached::ForgetCached;
pub use locate::Locate;
pub use measure_distance::MeasureDistance;
pub use update_database::UpdateDatabase;
