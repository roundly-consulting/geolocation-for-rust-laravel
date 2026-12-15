//! The contract's implementation: each method runs one action.

use std::sync::Arc;

use package_toolkit_for_rust_laravel::async_trait;

use crate::actions::{BuildDistanceMatrix, FlushCache, ForgetCached, Locate, MeasureDistance, UpdateDatabase};
use crate::pipeline::Registry;
use crate::{
    CachedQuery, DatabaseUpdate, Distance, DistanceMatrix, DistanceMatrixQuery, DistanceQuery, GeolocationApi,
    GeolocationError, GeolocationProvider, GeolocationQuery, Location, Scope,
};

/// The package's API, for dependency injection. The provider registers one as the
/// [`GeolocationApi`] instance; build another with [`new`](Self::new) (its added providers are
/// its own).
#[derive(Debug, Clone, Default)]
pub struct GeolocationManager {
    registry: Arc<Registry>,
}

impl GeolocationManager {
    /// A manager with no added providers.
    pub fn new() -> Self {
        Self::default()
    }

    /// The [`Locate`] action, sharing this manager's added providers.
    pub fn locator(&self) -> Locate {
        Locate::new(Arc::clone(&self.registry))
    }

    /// The [`MeasureDistance`] action, sharing this manager's added providers.
    pub fn distance_measurer(&self) -> MeasureDistance {
        MeasureDistance::new(Arc::clone(&self.registry))
    }

    /// The [`BuildDistanceMatrix`] action, sharing this manager's added providers.
    pub fn matrix_builder(&self) -> BuildDistanceMatrix {
        BuildDistanceMatrix::new(Arc::clone(&self.registry))
    }
}

#[async_trait]
impl GeolocationApi for GeolocationManager {
    async fn locate_with(&self, query: GeolocationQuery, scope: &Scope) -> Result<Option<Location>, GeolocationError> {
        self.locator().execute(query, scope).await
    }

    async fn distance_with(&self, query: DistanceQuery, scope: &Scope) -> Result<Option<Distance>, GeolocationError> {
        self.distance_measurer().execute(query, scope).await
    }

    async fn distance_matrix_with(
        &self,
        query: DistanceMatrixQuery,
        scope: &Scope,
    ) -> Result<DistanceMatrix, GeolocationError> {
        self.matrix_builder().execute(query, scope).await
    }

    async fn update_database(&self, update: DatabaseUpdate) -> Result<String, GeolocationError> {
        UpdateDatabase.execute(update).await
    }

    async fn forget(&self, query: CachedQuery) -> Result<bool, GeolocationError> {
        ForgetCached.execute(query).await
    }

    async fn flush_cache(&self) -> Result<(), GeolocationError> {
        FlushCache.execute().await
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
