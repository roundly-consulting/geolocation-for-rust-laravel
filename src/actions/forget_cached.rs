use crate::cache::{Kind, LookupCache};
use crate::{CachedQuery, GeolocationConfig, GeolocationError};

/// Drops one cached lookup or distance, so the next call asks the providers again.
#[derive(Debug, Clone, Default)]
pub struct ForgetCached;

impl ForgetCached {
    /// Whether an entry was dropped.
    ///
    /// # Errors
    ///
    /// When the cache fails, or outside an application.
    pub async fn execute(&self, query: CachedQuery) -> Result<bool, GeolocationError> {
        let cache = LookupCache::open(&GeolocationConfig::current())?;
        let kind = match query {
            CachedQuery::Location(_) => Kind::Locate,
            CachedQuery::Distance(_) => Kind::Distance,
        };
        let key = cache.key(kind, &query.cache_key()).await?;
        cache.forget(&key).await
    }
}
