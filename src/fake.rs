//! A fake for tests: answers from seeded results, records every call, and asserts on them.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};

use package_toolkit_for_rust_laravel::async_trait;

use crate::config::MaxMindDatabaseConfig;
use crate::php;
use crate::pipeline::Registry;
use crate::{
    CachedQuery, Coordinates, DatabaseUpdate, Distance, DistanceMatrix, DistanceMatrixQuery, DistanceQuery,
    DistanceType, GeolocationApi, GeolocationError, GeolocationProvider, GeolocationQuery, Location, Scope,
};

/// Stands in for the manager in tests: no provider is asked, no request leaves.
///
/// A lookup answers the location seeded for its key (the IP address, else the address, else
/// `"latitude,longitude"`), else the seeded default. A distance answers the seeded distance; a
/// matrix has no rows. Every call is recorded for the `assert_*` methods, which panic with the
/// PHP twin's messages.
///
/// ```
/// use geolocation_for_rust_laravel::{GeolocationApi, GeolocationFake, GeolocationType, Location};
///
/// # laravel::testing::__run(async {
/// let fake = GeolocationFake::new()
///     .seed("8.8.8.8", Location::new("Mountain View, US", "", "Mountain View", "US", 37.4, -122.1, GeolocationType::Ip));
///
/// let location = fake.locate_ip("8.8.8.8").await.unwrap();
///
/// assert_eq!(location.unwrap().city, "Mountain View");
/// fake.assert_located("8.8.8.8");
/// # });
/// ```
#[derive(Debug, Default)]
pub struct GeolocationFake {
    state: Mutex<State>,
    registry: Arc<Registry>,
}

#[derive(Debug, Default)]
struct State {
    results: HashMap<String, Location>,
    default: Option<Location>,
    distance: Option<Distance>,
    located: Vec<String>,
    providers_used: Vec<String>,
    distances: Vec<DistanceQuery>,
    database_updates: Vec<DatabaseUpdate>,
    forgotten: Vec<CachedQuery>,
    flushes: usize,
}

impl GeolocationFake {
    /// A fake with nothing seeded.
    pub fn new() -> Self {
        Self::default()
    }

    /// Swaps a new fake into `app` in place of the manager, and returns it. The providers added
    /// with [`extend`](GeolocationApi::extend) before stay registered, as the PHP twin's fake
    /// inherits them.
    ///
    /// # Panics
    ///
    /// When the application fails to boot (see `Application::resolve`).
    pub async fn install(app: &laravel::Application) -> Arc<Self> {
        let current = app.resolve::<dyn GeolocationApi>().await;
        let fake = Arc::new(Self::new());
        for (name, provider) in current.extensions() {
            fake.registry.extend(&name, provider);
        }
        app.swap_as(Arc::clone(&fake) as Arc<dyn GeolocationApi>);
        fake
    }

    /// Answers lookups whose key is `key` with `location`.
    #[must_use]
    pub fn seed(self, key: impl Into<String>, location: Location) -> Self {
        self.lock().results.insert(key.into(), location);
        self
    }

    /// Answers every other lookup with `location`.
    #[must_use]
    pub fn seed_default(self, location: Option<Location>) -> Self {
        self.lock().default = location;
        self
    }

    /// Answers every distance with `distance`.
    #[must_use]
    pub fn seed_distance(self, distance: Option<Distance>) -> Self {
        self.lock().distance = distance;
        self
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The pinned providers, recorded as used; each must be registered.
    fn record_pinned(&self, scope: &Scope) -> Result<(), GeolocationError> {
        let Some(pinned) = scope.pinned() else { return Ok(()) };
        if let Some(unknown) = pinned.iter().find(|name| !self.is_registered(name)) {
            return Err(GeolocationError::UnknownProvider { name: unknown.clone() });
        }
        self.lock().providers_used.extend(pinned.iter().cloned());
        Ok(())
    }

    /// Panics unless a lookup with this key was made.
    ///
    /// # Panics
    ///
    /// When none was.
    pub fn assert_located(&self, key: &str) {
        assert!(
            self.lock().located.iter().any(|located| located == key),
            "Failed asserting that [{key}] was located."
        );
    }

    /// Panics if any lookup was made.
    ///
    /// # Panics
    ///
    /// When one was.
    pub fn assert_nothing_located(&self) {
        assert!(
            self.lock().located.is_empty(),
            "Failed asserting that nothing was located."
        );
    }

    /// Panics unless a call pinned `name`.
    ///
    /// # Panics
    ///
    /// When none did.
    pub fn assert_provider_used(&self, name: &str) {
        assert!(
            self.lock().providers_used.iter().any(|used| used == name),
            "Failed asserting that provider [{name}] was used."
        );
    }

    /// Panics if a call pinned `name`.
    ///
    /// # Panics
    ///
    /// When one did.
    pub fn assert_provider_not_used(&self, name: &str) {
        assert!(
            !self.lock().providers_used.iter().any(|used| used == name),
            "Failed asserting that provider [{name}] was not used."
        );
    }

    /// Panics unless a distance matching the given parts (each `None` matches any) was asked.
    ///
    /// # Panics
    ///
    /// When none was.
    pub fn assert_distance_requested(
        &self,
        from: Option<Coordinates>,
        to: Option<Coordinates>,
        kind: Option<DistanceType>,
    ) {
        let same = |point: Result<Coordinates, GeolocationError>, expected: Option<Coordinates>| {
            expected.is_none_or(|expected| point.is_ok_and(|point| point.to_value() == expected.to_value()))
        };
        let matched = self.lock().distances.iter().any(|query| {
            same(query.from(), from) && same(query.to(), to) && kind.is_none_or(|kind| query.kind == kind)
        });
        let message = if from.is_none() && to.is_none() && kind.is_none() {
            "Failed asserting that a distance was requested."
        } else {
            "Failed asserting that a matching distance was requested."
        };
        assert!(matched, "{message}");
    }

    /// Panics if any distance was asked.
    ///
    /// # Panics
    ///
    /// When one was.
    pub fn assert_no_distance_requested(&self) {
        let count = self.lock().distances.len();
        assert!(
            count == 0,
            "Failed asserting that no distance was requested ({count} were)."
        );
    }

    /// Panics unless the database was updated (with `edition`, when given).
    ///
    /// # Panics
    ///
    /// When it wasn't.
    pub fn assert_database_updated(&self, edition: Option<&str>) {
        let matched = self
            .lock()
            .database_updates
            .iter()
            .any(|update| edition.is_none_or(|edition| update.edition.as_deref() == Some(edition)));
        match edition {
            None => assert!(matched, "Failed asserting that the MaxMind database was updated."),
            Some(edition) => assert!(
                matched,
                "Failed asserting that the MaxMind database [{edition}] was updated."
            ),
        }
    }

    /// Panics if the database was updated.
    ///
    /// # Panics
    ///
    /// When it was.
    pub fn assert_database_not_updated(&self) {
        assert!(
            self.lock().database_updates.is_empty(),
            "Failed asserting that the MaxMind database was not updated."
        );
    }

    /// Panics unless `query` was forgotten.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    pub fn assert_forgotten(&self, query: &CachedQuery) {
        let matched = self.lock().forgotten.iter().any(|forgotten| {
            std::mem::discriminant(forgotten) == std::mem::discriminant(query)
                && forgotten.cache_key() == query.cache_key()
        });
        assert!(matched, "Failed asserting that the query was forgotten.");
    }

    /// Panics if anything was forgotten.
    ///
    /// # Panics
    ///
    /// When something was.
    pub fn assert_nothing_forgotten(&self) {
        assert!(
            self.lock().forgotten.is_empty(),
            "Failed asserting that nothing was forgotten."
        );
    }

    /// Panics unless the cache was flushed.
    ///
    /// # Panics
    ///
    /// When it wasn't.
    pub fn assert_cache_flushed(&self) {
        assert!(
            self.lock().flushes > 0,
            "Failed asserting that the geolocation cache was flushed."
        );
    }

    /// Panics if the cache was flushed.
    ///
    /// # Panics
    ///
    /// When it was.
    pub fn assert_cache_not_flushed(&self) {
        assert!(
            self.lock().flushes == 0,
            "Failed asserting that the geolocation cache was not flushed."
        );
    }
}

/// The key a lookup is seeded and recorded under.
fn key_for(query: &GeolocationQuery) -> String {
    if let Some(ip) = &query.ip_address {
        return ip.clone();
    }
    if let Some(address) = &query.address {
        return address.clone();
    }
    match (query.latitude, query.longitude) {
        (Some(latitude), Some(longitude)) => format!("{},{}", php::decimal(latitude), php::decimal(longitude)),
        _ => String::new(),
    }
}

#[async_trait]
impl GeolocationApi for GeolocationFake {
    async fn locate_with(&self, query: GeolocationQuery, scope: &Scope) -> Result<Option<Location>, GeolocationError> {
        self.record_pinned(scope)?;
        let key = key_for(&query);
        let mut state = self.lock();
        state.located.push(key.clone());
        Ok(state.results.get(&key).cloned().or_else(|| state.default.clone()))
    }

    async fn distance_with(&self, query: DistanceQuery, scope: &Scope) -> Result<Option<Distance>, GeolocationError> {
        self.record_pinned(scope)?;
        let mut state = self.lock();
        state.distances.push(query);
        Ok(state.distance.clone())
    }

    async fn distance_matrix_with(
        &self,
        query: DistanceMatrixQuery,
        scope: &Scope,
    ) -> Result<DistanceMatrix, GeolocationError> {
        self.record_pinned(scope)?;
        Ok(DistanceMatrix {
            origins: query.origins,
            destinations: query.destinations,
            rows: Vec::new(),
        })
    }

    async fn update_database(&self, update: DatabaseUpdate) -> Result<String, GeolocationError> {
        // Resolved like the real action: a blank edition or path is not set.
        let config = MaxMindDatabaseConfig::current();
        let edition = update
            .edition
            .filter(|edition| !edition.is_empty())
            .or_else(|| Some(config.edition.clone()).filter(|edition| !edition.trim().is_empty()))
            .unwrap_or_else(|| "GeoLite2-City".to_owned());
        let path = update
            .path
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| config.database_path());
        self.lock().database_updates.push(DatabaseUpdate {
            edition: Some(edition),
            path: Some(path.clone()),
        });
        Ok(path)
    }

    async fn forget(&self, query: CachedQuery) -> Result<bool, GeolocationError> {
        self.lock().forgotten.push(query);
        Ok(true)
    }

    async fn flush_cache(&self) -> Result<(), GeolocationError> {
        self.lock().flushes += 1;
        Ok(())
    }

    fn extend(&self, name: &str, provider: Arc<dyn GeolocationProvider>) {
        self.registry.extend(name, provider);
    }

    fn is_registered(&self, name: &str) -> bool {
        self.registry.is_registered(name)
    }

    fn extensions(&self) -> Vec<(String, Arc<dyn GeolocationProvider>)> {
        self.registry.extensions()
    }
}
