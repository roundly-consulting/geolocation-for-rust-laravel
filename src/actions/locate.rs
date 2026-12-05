use std::sync::Arc;

use crate::cache::{Kind, LookupCache};
use crate::pipeline::{Registry, resolve_location};
use crate::{GeolocationConfig, GeolocationError, GeolocationQuery, GeolocationType, Location, Scope};

/// Resolves a location: from the cache when it is on and the call has no overrides, else by
/// asking the pipeline's providers in turn.
///
/// The configured default location is never cached: it answers because the real providers
/// didn't, and caching it would keep serving it for the whole TTL after they recover.
#[derive(Debug, Clone)]
pub struct Locate {
    registry: Arc<crate::pipeline::Registry>,
}

impl Locate {
    pub(crate) fn new(registry: Arc<Registry>) -> Self {
        Self { registry }
    }

    /// The location, `None` when no provider knows it.
    ///
    /// # Errors
    ///
    /// When a provider fails in a way other than being unavailable (a rate limit, a corrupt
    /// database, a malformed answer), when a provider name is unknown, or when the cache fails.
    pub async fn execute(&self, query: GeolocationQuery, scope: &Scope) -> Result<Option<Location>, GeolocationError> {
        let config = GeolocationConfig::current();
        // One key, built once, for the read and the write: a flush during the lookup must not
        // file this result under the new generation.
        let cached = if scope.is_default() && config.cache_enabled {
            let cache = LookupCache::open(&config)?;
            let key = cache.key(Kind::Locate, &query.cache_key()).await?;
            if let Some(location) = cache.get(&key).await?.as_ref().and_then(Location::from_value) {
                return Ok(Some(location));
            }
            Some((cache, key))
        } else {
            None
        };
        let resolved = resolve_location(&self.registry, &query, scope).await?;
        if let (Some((cache, key)), Some(location)) = (cached, &resolved)
            && location.kind != GeolocationType::Default
        {
            cache.put(&key, location.to_value()).await?;
        }
        Ok(resolved)
    }
}
