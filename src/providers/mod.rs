//! The providers the pipeline asks, and the contract a custom one implements.

mod default;
pub(crate) mod google;
pub(crate) mod http;
mod ip2location;
mod ipinfo;
mod maxmind_database;
mod maxmind_web;

use std::net::IpAddr;
use std::time::Duration;

use package_toolkit_for_rust_laravel::async_trait;
use package_toolkit_for_rust_laravel::config::Secret;

pub(crate) use default::DefaultLocation;
pub(crate) use google::Google;
pub(crate) use ip2location::Ip2Location;
pub(crate) use ipinfo::IpInfo;
pub(crate) use maxmind_database::MaxMindDatabase;
pub(crate) use maxmind_web::MaxMindWeb;

use crate::{
    Coordinates, Distance, DistanceMatrix, DistanceQuery, DistanceType, GeolocationConfig, GeolocationError,
    GeolocationQuery, Location, ProviderContext,
};

/// A source of locations, distances or distance matrices: a bundled provider, or one an
/// application adds with [`extend`](crate::GeolocationApi::extend).
///
/// Every method answers `Ok(None)` by default, which the pipeline reads as "not mine, ask the
/// next provider". Return [`GeolocationError::ProviderUnavailable`] when the service can't be
/// reached or refuses the request: the pipeline moves on too. Any other error stops the
/// pipeline and reaches the caller.
///
/// ```
/// use geolocation_for_rust_laravel::{
///     GeolocationError, GeolocationProvider, GeolocationQuery, GeolocationType, Location, ProviderContext,
/// };
/// use package_toolkit_for_rust_laravel::async_trait;
///
/// struct Office;
///
/// #[async_trait]
/// impl GeolocationProvider for Office {
///     async fn locate(
///         &self,
///         query: &GeolocationQuery,
///         _context: &ProviderContext,
///     ) -> Result<Option<Location>, GeolocationError> {
///         Ok((query.ip_address.as_deref() == Some("10.0.0.1"))
///             .then(|| Location::new("Office", "", "Bratislava", "SK", 48.1, 17.1, GeolocationType::Ip)))
///     }
/// }
/// ```
#[async_trait]
pub trait GeolocationProvider: Send + Sync {
    /// The location the query names, if this provider knows it.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::ProviderUnavailable`] to skip to the next provider; anything else
    /// stops the pipeline.
    async fn locate(
        &self,
        query: &GeolocationQuery,
        context: &ProviderContext,
    ) -> Result<Option<Location>, GeolocationError> {
        let _ = (query, context);
        Ok(None)
    }

    /// The travel distance the query asks for, if this provider measures distances.
    ///
    /// # Errors
    ///
    /// As [`locate`](Self::locate).
    async fn distance(
        &self,
        query: &DistanceQuery,
        context: &ProviderContext,
    ) -> Result<Option<Distance>, GeolocationError> {
        let _ = (query, context);
        Ok(None)
    }

    /// Every origin's distance to every destination, if this provider measures matrices. The
    /// first provider in the pipeline that does answers the whole matrix.
    ///
    /// # Errors
    ///
    /// When the provider fails outside a single tile (the bundled Google provider degrades an
    /// unavailable tile to empty cells).
    async fn distance_matrix(
        &self,
        origins: &[Coordinates],
        destinations: &[Coordinates],
        kind: DistanceType,
        context: &ProviderContext,
    ) -> Result<Option<DistanceMatrix>, GeolocationError> {
        let _ = (origins, destinations, kind, context);
        Ok(None)
    }
}

/// `filter_var($ip, FILTER_VALIDATE_IP)`: a dotted IPv4 address (no leading zeros) or an IPv6
/// address.
pub(crate) fn valid_ip(ip: &str) -> bool {
    ip.parse::<IpAddr>().is_ok()
}

/// The IP a query asks for, when it is a valid address.
pub(crate) fn query_ip(query: &GeolocationQuery) -> Option<&str> {
    query.ip_address.as_deref().filter(|ip| valid_ip(ip))
}

/// The override token, else the configured one; blank is none.
pub(crate) fn token(context: &ProviderContext, configured: Option<&Secret>) -> Option<String> {
    context
        .token()
        .or_else(|| configured.map(Secret::expose).filter(|token| !token.is_empty()))
        .map(str::to_owned)
}

/// The override timeout, else `GEOLOCATION_TIMEOUT`.
pub(crate) fn timeout(context: &ProviderContext) -> Duration {
    Duration::from_secs(
        context
            .timeout()
            .unwrap_or_else(|| GeolocationConfig::current().timeout_seconds()),
    )
}

/// `trim(implode(' ', array_filter([trim(implode(', ', array_filter([$city, $region]))), $country])))`.
pub(crate) fn city_region_country(city: &str, region: &str, country: &str) -> String {
    let head = crate::php::join_filtered(", ", &[city, region]);
    let head = crate::php::trim(&head);
    crate::php::trim(&crate::php::join_filtered(" ", &[head, country])).to_owned()
}

#[cfg(test)]
mod contract_tests;
