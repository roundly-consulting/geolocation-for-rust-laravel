//! The lookup cache: `{prefix}:v{generation}:{locate|distance}:{hash}`, with a generation
//! counter at `{prefix}:generation` that [`flush_cache`](crate::GeolocationApi::flush_cache)
//! moves forward, so a flush drops every entry at once without scanning the store.

use std::time::Duration;

use laravel::cache::Repository;
use laravel::context::Context;
use serde::Serialize;
use serde_json::Value;

use crate::php;
use crate::{GeolocationConfig, GeolocationError};

/// How long the generation counter lives: long enough to outlast any entry.
const GENERATION_TTL: Duration = Duration::from_hours(10 * 365 * 24);

/// The longest entry lifetime used (a longer `GEOLOCATION_CACHE_TTL` is capped).
const MAX_TTL: Duration = Duration::from_hours(100 * 365 * 24);

/// What a cache entry holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A location lookup.
    Locate,
    /// A distance.
    Distance,
}

impl Kind {
    fn as_str(self) -> &'static str {
        match self {
            Self::Locate => "locate",
            Self::Distance => "distance",
        }
    }
}

/// The configured cache store.
pub(crate) struct LookupCache {
    store: Repository,
    prefix: String,
    ttl: Duration,
}

impl LookupCache {
    /// The store `GEOLOCATION_CACHE_STORE` names (the default store when unset).
    pub(crate) fn open(config: &GeolocationConfig) -> Result<Self, GeolocationError> {
        if Context::current().is_none() {
            return Err(GeolocationError::NoApplication);
        }
        let manager = laravel::cache::manager();
        let store = match config
            .cache_store
            .as_deref()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        {
            Some(name) => manager.store(name),
            None => manager.default_store(),
        }
        .map_err(GeolocationError::framework)?;
        Ok(Self {
            store,
            prefix: config.cache_prefix.clone(),
            ttl: config.cache_ttl().min(MAX_TTL),
        })
    }

    /// The entry key for the query hash `hash`, under the current generation.
    pub(crate) async fn key(&self, kind: Kind, hash: &str) -> Result<String, GeolocationError> {
        Ok(format!(
            "{}:v{}:{}:{hash}",
            self.prefix,
            self.generation().await?,
            kind.as_str()
        ))
    }

    /// The stored entry, if any.
    pub(crate) async fn get(&self, key: &str) -> Result<Option<Value>, GeolocationError> {
        self.store.get::<Value>(key).await.map_err(GeolocationError::framework)
    }

    /// Stores an entry for the configured lifetime.
    pub(crate) async fn put(&self, key: &str, value: impl Serialize + Send) -> Result<(), GeolocationError> {
        self.store
            .put(key, value, self.ttl)
            .await
            .map_err(GeolocationError::framework)
    }

    /// Drops an entry; whether there was one.
    pub(crate) async fn forget(&self, key: &str) -> Result<bool, GeolocationError> {
        self.store.forget(key).await.map_err(GeolocationError::framework)
    }

    /// Moves the generation forward, orphaning every entry.
    pub(crate) async fn flush(&self) -> Result<(), GeolocationError> {
        let next = self.generation().await?.saturating_add(1);
        self.store
            .put(&self.generation_key(), next, GENERATION_TTL)
            .await
            .map_err(GeolocationError::framework)
    }

    /// `(int) $cache->get('{prefix}:generation', 0)`.
    async fn generation(&self) -> Result<i64, GeolocationError> {
        let stored = self.get(&self.generation_key()).await?;
        Ok(match stored {
            Some(Value::Number(number)) => number
                .as_i64()
                .or_else(|| number.as_f64().and_then(php::int_cast_float))
                .unwrap_or(0),
            Some(Value::String(text)) => php::int_cast_str(&text),
            Some(Value::Bool(flag)) => i64::from(flag),
            None | Some(_) => 0,
        })
    }

    fn generation_key(&self) -> String {
        format!("{}:generation", self.prefix)
    }
}
