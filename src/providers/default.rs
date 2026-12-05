//! The configured fallback location.

use package_toolkit_for_rust_laravel::async_trait;

use super::GeolocationProvider;
use crate::{GeolocationConfig, GeolocationError, GeolocationQuery, GeolocationType, Location, ProviderContext};

/// The PHP twin's `DefaultLocationProvider`: the `GEOLOCATION_DEFAULT_*` location, unless it is
/// empty.
pub(crate) struct DefaultLocation;

impl DefaultLocation {
    /// The configured default location, `None` when it is empty.
    pub(crate) fn configured() -> Option<Location> {
        let config = GeolocationConfig::current();
        let location = Location::new(
            config.default_human_readable,
            config.default_street,
            config.default_city,
            config.default_country,
            config.default_latitude.get(),
            config.default_longitude.get(),
            GeolocationType::Default,
        );
        (!location.is_empty()).then_some(location)
    }
}

#[async_trait]
impl GeolocationProvider for DefaultLocation {
    async fn locate(
        &self,
        _query: &GeolocationQuery,
        _context: &ProviderContext,
    ) -> Result<Option<Location>, GeolocationError> {
        Ok(Self::configured())
    }
}
