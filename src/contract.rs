//! The package's API: the contract the manager and the fake implement, and the per-call scope
//! built on it.

use std::collections::HashSet;
use std::sync::Arc;

use package_toolkit_for_rust_laravel::async_trait;

use crate::{
    CachedQuery, Coordinates, DatabaseUpdate, Distance, DistanceMatrix, DistanceMatrixQuery, DistanceQuery,
    DistanceType, GeolocationError, GeolocationProvider, GeolocationQuery, Location, ProviderSettings, Scope,
};

/// Everything the package offers an application: location lookups (IP, address, coordinates),
/// travel distances and matrices, the MaxMind database update and the lookup cache.
///
/// Resolve it with [`geolocation()`](crate::geolocation); a test swaps in
/// [`GeolocationFake`](crate::GeolocationFake).
#[async_trait]
pub trait GeolocationApi: Send + Sync {
    /// Resolves `query` with the providers and overrides of `scope`.
    ///
    /// # Errors
    ///
    /// When a provider fails in a way other than being unavailable, a provider name is
    /// unknown, or the cache fails.
    async fn locate_with(&self, query: GeolocationQuery, scope: &Scope) -> Result<Option<Location>, GeolocationError>;

    /// Measures `query` with the providers and overrides of `scope`.
    ///
    /// # Errors
    ///
    /// As [`locate_with`](Self::locate_with).
    async fn distance_with(&self, query: DistanceQuery, scope: &Scope) -> Result<Option<Distance>, GeolocationError>;

    /// Builds the matrix `query` asks for with the providers and overrides of `scope`.
    ///
    /// # Errors
    ///
    /// When a provider name is unknown, or the provider fails outside a single tile.
    async fn distance_matrix_with(
        &self,
        query: DistanceMatrixQuery,
        scope: &Scope,
    ) -> Result<DistanceMatrix, GeolocationError>;

    /// Downloads and installs a MaxMind database; the path it was written to.
    ///
    /// # Errors
    ///
    /// When the license key or destination is missing, or the download or unpacking fails.
    async fn update_database(&self, update: DatabaseUpdate) -> Result<String, GeolocationError>;

    /// Drops one cached lookup or distance; whether there was one.
    ///
    /// # Errors
    ///
    /// When the cache fails.
    async fn forget(&self, query: CachedQuery) -> Result<bool, GeolocationError>;

    /// Drops every cached lookup and distance.
    ///
    /// # Errors
    ///
    /// When the cache fails.
    async fn flush_cache(&self) -> Result<(), GeolocationError>;

    /// Adds a provider under `name` (replacing one with that name). Add it to the pipeline with
    /// `GEOLOCATION_PIPELINE`, or ask it directly with [`using`](Scoped::using).
    fn extend(&self, name: &str, provider: Arc<dyn GeolocationProvider>);

    /// Whether `name` is an added provider or an available bundled one.
    fn is_registered(&self, name: &str) -> bool;

    /// The providers added with [`extend`](Self::extend), by name, so a fake swapped in for this
    /// API keeps them.
    #[doc(hidden)]
    fn extensions(&self) -> Vec<(String, Arc<dyn GeolocationProvider>)> {
        Vec::new()
    }

    /// Locates `query` with the configured pipeline.
    ///
    /// # Errors
    ///
    /// As [`locate_with`](Self::locate_with).
    async fn locate(&self, query: GeolocationQuery) -> Result<Option<Location>, GeolocationError> {
        self.locate_with(query, &Scope::default()).await
    }

    /// Locates an IP address.
    ///
    /// # Errors
    ///
    /// As [`locate_with`](Self::locate_with).
    async fn locate_ip(&self, ip: &str) -> Result<Option<Location>, GeolocationError> {
        self.locate(GeolocationQuery::for_ip(ip)).await
    }

    /// Geocodes an address.
    ///
    /// # Errors
    ///
    /// As [`locate_with`](Self::locate_with).
    async fn locate_address(&self, address: &str) -> Result<Option<Location>, GeolocationError> {
        self.locate(GeolocationQuery::for_address(address)).await
    }

    /// Reverse-geocodes a point.
    ///
    /// # Errors
    ///
    /// As [`locate_with`](Self::locate_with).
    async fn locate_coordinates(&self, coordinates: Coordinates) -> Result<Option<Location>, GeolocationError> {
        self.locate(GeolocationQuery::for_coordinates(coordinates)).await
    }

    /// Locates each IP address once (failures answer `None`), in the order given.
    ///
    /// # Errors
    ///
    /// Never for a lookup; kept fallible for implementations that need it.
    async fn batch(&self, ips: Vec<String>) -> Result<Vec<(String, Option<Location>)>, GeolocationError> {
        let mut seen = HashSet::new();
        let mut results = Vec::new();
        for ip in ips {
            if !seen.insert(ip.clone()) {
                continue;
            }
            let location = self.locate_ip(&ip).await.unwrap_or(None);
            results.push((ip, location));
        }
        Ok(results)
    }

    /// Measures the travel distance `query` asks for.
    ///
    /// # Errors
    ///
    /// As [`locate_with`](Self::locate_with).
    async fn distance(&self, query: DistanceQuery) -> Result<Option<Distance>, GeolocationError> {
        self.distance_with(query, &Scope::default()).await
    }

    /// Measures the travel distance from `from` to `to`.
    ///
    /// # Errors
    ///
    /// As [`locate_with`](Self::locate_with).
    async fn distance_between(
        &self,
        from: Coordinates,
        to: Coordinates,
        kind: DistanceType,
    ) -> Result<Option<Distance>, GeolocationError> {
        self.distance(DistanceQuery::between(from, to, kind)).await
    }

    /// Every origin's distance to every destination.
    ///
    /// # Errors
    ///
    /// As [`distance_matrix_with`](Self::distance_matrix_with).
    async fn distance_matrix(&self, query: DistanceMatrixQuery) -> Result<DistanceMatrix, GeolocationError> {
        self.distance_matrix_with(query, &Scope::default()).await
    }
}

impl dyn GeolocationApi + '_ {
    /// Asks exactly these providers, in this order, instead of the pipeline. A scoped call is
    /// never cached.
    pub fn using<I, S>(&self, providers: I) -> Scoped<'_>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Scoped::new(self).using(providers)
    }

    /// Asks only `name`.
    pub fn provider(&self, name: &str) -> Scoped<'_> {
        Scoped::new(self).using([name])
    }

    /// Authenticates `provider` with `token` (a token, key or license key) for one call.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::UnknownProvider`] when `provider` isn't registered.
    pub fn with_token(&self, provider: &str, token: &str) -> Result<Scoped<'_>, GeolocationError> {
        Scoped::new(self).with_token(provider, token)
    }

    /// Gives every provider `seconds` to answer, for one call.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::InvalidConfiguration`] for `0`.
    pub fn with_timeout(&self, seconds: u64) -> Result<Scoped<'_>, GeolocationError> {
        Scoped::new(self).with_timeout(seconds)
    }

    /// Overrides `provider`'s settings for one call.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::UnknownProvider`] when `provider` isn't registered, and
    /// [`GeolocationError::InvalidConfiguration`] for a timeout of `0`.
    pub fn with_config(&self, provider: &str, settings: ProviderSettings) -> Result<Scoped<'_>, GeolocationError> {
        Scoped::new(self).with_config(provider, settings)
    }
}

/// The API with per-call providers and overrides: [`using`](Scoped::using),
/// [`with_token`](Scoped::with_token), [`with_timeout`](Scoped::with_timeout) and
/// [`with_config`](Scoped::with_config) chain, and each lookup method runs with them.
///
/// Nothing a scope sets outlives it: it isn't shared state, so it can't leak into other calls,
/// tasks or queued jobs.
///
/// ```ignore
/// let location = geolocation()
///     .await?
///     .using(["google"])
///     .with_token("google", &key)?
///     .locate_address("Hlavná 1, Žilina")
///     .await?;
/// ```
#[derive(Clone)]
pub struct Scoped<'a> {
    api: &'a dyn GeolocationApi,
    scope: Scope,
}

impl std::fmt::Debug for Scoped<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Scoped")
            .field("scope", &self.scope)
            .finish_non_exhaustive()
    }
}

impl<'a> Scoped<'a> {
    fn new(api: &'a dyn GeolocationApi) -> Self {
        Self {
            api,
            scope: Scope::default(),
        }
    }

    /// The scope the calls run with.
    pub fn scope(&self) -> &Scope {
        &self.scope
    }

    /// Asks exactly these providers, in this order.
    #[must_use]
    pub fn using<I, S>(mut self, providers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.scope = self.scope.only(providers);
        self
    }

    /// Asks only `name`.
    #[must_use]
    pub fn provider(self, name: &str) -> Self {
        self.using([name])
    }

    /// Authenticates `provider` with `token`.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::UnknownProvider`] when `provider` isn't registered.
    pub fn with_token(self, provider: &str, token: &str) -> Result<Self, GeolocationError> {
        self.with_config(provider, ProviderSettings::new().token(token))
    }

    /// Gives every provider `seconds` to answer.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::InvalidConfiguration`] for `0`.
    pub fn with_timeout(mut self, seconds: u64) -> Result<Self, GeolocationError> {
        check_timeout(seconds)?;
        self.scope = self.scope.timeout(seconds);
        Ok(self)
    }

    /// Overrides `provider`'s settings.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::UnknownProvider`] when `provider` isn't registered, and
    /// [`GeolocationError::InvalidConfiguration`] for a timeout of `0`.
    pub fn with_config(mut self, provider: &str, settings: ProviderSettings) -> Result<Self, GeolocationError> {
        if !self.api.is_registered(provider) {
            return Err(GeolocationError::UnknownProvider {
                name: provider.to_owned(),
            });
        }
        let scope = self.scope.configure(provider, settings);
        for seconds in scope.timeouts() {
            check_timeout(seconds)?;
        }
        self.scope = scope;
        Ok(self)
    }

    /// Locates `query`.
    ///
    /// # Errors
    ///
    /// As [`GeolocationApi::locate_with`].
    pub async fn locate(&self, query: GeolocationQuery) -> Result<Option<Location>, GeolocationError> {
        self.api.locate_with(query, &self.scope).await
    }

    /// Locates an IP address.
    ///
    /// # Errors
    ///
    /// As [`GeolocationApi::locate_with`].
    pub async fn locate_ip(&self, ip: &str) -> Result<Option<Location>, GeolocationError> {
        self.locate(GeolocationQuery::for_ip(ip)).await
    }

    /// Geocodes an address.
    ///
    /// # Errors
    ///
    /// As [`GeolocationApi::locate_with`].
    pub async fn locate_address(&self, address: &str) -> Result<Option<Location>, GeolocationError> {
        self.locate(GeolocationQuery::for_address(address)).await
    }

    /// Reverse-geocodes a point.
    ///
    /// # Errors
    ///
    /// As [`GeolocationApi::locate_with`].
    pub async fn locate_coordinates(&self, coordinates: Coordinates) -> Result<Option<Location>, GeolocationError> {
        self.locate(GeolocationQuery::for_coordinates(coordinates)).await
    }

    /// Measures a travel distance.
    ///
    /// # Errors
    ///
    /// As [`GeolocationApi::distance_with`].
    pub async fn distance(&self, query: DistanceQuery) -> Result<Option<Distance>, GeolocationError> {
        self.api.distance_with(query, &self.scope).await
    }

    /// Measures the travel distance from `from` to `to`.
    ///
    /// # Errors
    ///
    /// As [`GeolocationApi::distance_with`].
    pub async fn distance_between(
        &self,
        from: Coordinates,
        to: Coordinates,
        kind: DistanceType,
    ) -> Result<Option<Distance>, GeolocationError> {
        self.distance(DistanceQuery::between(from, to, kind)).await
    }

    /// Builds a distance matrix.
    ///
    /// # Errors
    ///
    /// As [`GeolocationApi::distance_matrix_with`].
    pub async fn distance_matrix(&self, query: DistanceMatrixQuery) -> Result<DistanceMatrix, GeolocationError> {
        self.api.distance_matrix_with(query, &self.scope).await
    }
}

fn check_timeout(seconds: u64) -> Result<(), GeolocationError> {
    if seconds == 0 {
        return Err(GeolocationError::InvalidConfiguration(
            package_toolkit_for_rust_laravel::config::ConfigError::invalid(
                "timeout override",
                0,
                "expected at least 1 second",
            ),
        ));
    }
    Ok(())
}
