use std::sync::Arc;

use crate::cache::{Kind, LookupCache};
use crate::pipeline::{Registry, resolve_distance};
use crate::{Distance, DistanceQuery, GeolocationConfig, GeolocationError, Scope};

/// Measures a travel distance: from the cache when it is on and the call has no overrides, else
/// by asking the pipeline's providers in turn.
#[derive(Debug, Clone)]
pub struct MeasureDistance {
    registry: Arc<Registry>,
}

impl MeasureDistance {
    pub(crate) fn new(registry: Arc<Registry>) -> Self {
        Self { registry }
    }

    /// The distance, `None` when no provider measures it.
    ///
    /// # Errors
    ///
    /// As [`Locate::execute`](super::Locate::execute).
    pub async fn execute(&self, query: DistanceQuery, scope: &Scope) -> Result<Option<Distance>, GeolocationError> {
        let config = GeolocationConfig::current();
        let cached = if scope.is_default() && config.cache_enabled {
            let cache = LookupCache::open(&config)?;
            let key = cache.key(Kind::Distance, &query.cache_key()).await?;
            if let Some(distance) = cache.get(&key).await?.as_ref().and_then(Distance::from_value) {
                return Ok(Some(distance));
            }
            Some((cache, key))
        } else {
            None
        };
        let resolved = resolve_distance(&self.registry, &query, scope).await?;
        if let (Some((cache, key)), Some(distance)) = (cached, &resolved) {
            cache.put(&key, distance.to_value()).await?;
        }
        Ok(resolved)
    }
}
