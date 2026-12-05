use crate::cache::LookupCache;
use crate::{GeolocationConfig, GeolocationError};

/// Drops every cached lookup and distance at once, by moving the cache generation forward.
#[derive(Debug, Clone, Default)]
pub struct FlushCache;

impl FlushCache {
    /// Flushes the cache.
    ///
    /// # Errors
    ///
    /// When the cache fails, or outside an application.
    pub async fn execute(&self) -> Result<(), GeolocationError> {
        LookupCache::open(&GeolocationConfig::current())?.flush().await
    }
}
