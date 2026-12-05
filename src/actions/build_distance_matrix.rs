use std::sync::Arc;

use crate::pipeline::Registry;
use crate::{DistanceMatrix, DistanceMatrixQuery, GeolocationError, Scope};

/// Measures every origin's distance to every destination with the first provider in the
/// pipeline that serves matrices (the bundled one is Google's Routes API). Without one, the
/// matrix has no rows.
///
/// Large grids are split into tiles within the API's element limit, using the fewest
/// requests; a tile the API can't serve leaves its cells empty instead of failing the grid.
#[derive(Debug, Clone)]
pub struct BuildDistanceMatrix {
    registry: Arc<Registry>,
}

impl BuildDistanceMatrix {
    pub(crate) fn new(registry: Arc<Registry>) -> Self {
        Self { registry }
    }

    /// The matrix. Never cached.
    ///
    /// # Errors
    ///
    /// When a provider name is unknown, or the provider fails outside a single tile.
    pub async fn execute(&self, query: DistanceMatrixQuery, scope: &Scope) -> Result<DistanceMatrix, GeolocationError> {
        for name in self.registry.provider_names(scope)? {
            let provider = self.registry.resolve(&name)?;
            if let Some(matrix) = provider
                .distance_matrix(&query.origins, &query.destinations, query.kind, &scope.context(&name))
                .await?
            {
                return Ok(matrix);
            }
        }
        Ok(DistanceMatrix {
            origins: query.origins,
            destinations: query.destinations,
            rows: Vec::new(),
        })
    }
}
