//! The local MaxMind database: IP lookups with no network call.

use package_toolkit_for_rust_laravel::async_trait;

use super::maxmind_web::to_location;
use super::{GeolocationProvider, query_ip};
use crate::config::MaxMindDatabaseConfig;
use crate::maxmind;
use crate::{GeolocationError, GeolocationQuery, Location, ProviderContext};

/// The PHP twin's `MaxMindDatabaseProvider`.
pub(crate) struct MaxMindDatabase;

#[async_trait]
impl GeolocationProvider for MaxMindDatabase {
    async fn locate(
        &self,
        query: &GeolocationQuery,
        context: &ProviderContext,
    ) -> Result<Option<Location>, GeolocationError> {
        let config = MaxMindDatabaseConfig::current();
        if !config.enabled {
            return Ok(None);
        }
        let Some(ip) = query_ip(query) else { return Ok(None) };
        let path = config.database_path();
        // A clear, actionable error when the database hasn't been downloaded yet, rather than the
        // reader's lower-level "not readable".
        if path.is_empty()
            || !tokio::fs::metadata(&path)
                .await
                .is_ok_and(|metadata| metadata.is_file())
        {
            return Err(GeolocationError::DatabaseMissing {
                path: Some(path).filter(|path| !path.is_empty()),
            });
        }
        let reader = maxmind::reader(&path).await?;
        let Some(record) = reader.get(ip)? else { return Ok(None) };
        to_location(&record.to_json())
            .map(Some)
            .map_err(|reason| GeolocationError::malformed(context.name(), reason))
    }
}
