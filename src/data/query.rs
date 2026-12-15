//! What to look up.

use serde::{Deserialize, Serialize};
use sha1::{Digest, Sha1};

use crate::php;
use crate::{Coordinates, DistanceType, GeolocationError};

/// A location lookup: an IP address, a pair of coordinates (reverse geocoding) or an address.
/// Each provider answers the parts it understands.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GeolocationQuery {
    /// The IP address to locate.
    pub ip_address: Option<String>,
    /// The latitude to reverse-geocode.
    pub latitude: Option<f64>,
    /// The longitude to reverse-geocode.
    pub longitude: Option<f64>,
    /// The address to geocode.
    pub address: Option<String>,
}

impl GeolocationQuery {
    /// Locate an IP address.
    pub fn for_ip(ip_address: impl Into<String>) -> Self {
        Self {
            ip_address: Some(ip_address.into()),
            ..Self::default()
        }
    }

    /// Reverse-geocode a point.
    pub fn for_coordinates(coordinates: Coordinates) -> Self {
        Self {
            latitude: Some(coordinates.latitude()),
            longitude: Some(coordinates.longitude()),
            ..Self::default()
        }
    }

    /// Geocode an address.
    pub fn for_address(address: impl Into<String>) -> Self {
        Self {
            address: Some(address.into()),
            ..Self::default()
        }
    }

    /// The point to reverse-geocode, when both halves are set.
    ///
    /// # Errors
    ///
    /// When a half is out of range.
    pub fn coordinates(&self) -> Result<Option<Coordinates>, GeolocationError> {
        match (self.latitude, self.longitude) {
            (Some(latitude), Some(longitude)) => Coordinates::new(latitude, longitude).map(Some),
            _ => Ok(None),
        }
    }

    /// The query's part of a cache key: `sha1` of its parts joined with `|`, floats as PHP
    /// writes them, as the PHP twin builds it.
    pub fn cache_key(&self) -> String {
        sha1_hex(&[
            self.ip_address.clone().unwrap_or_default(),
            self.latitude.map_or_default(php::float_to_string),
            self.longitude.map_or_default(php::float_to_string),
            self.address.clone().unwrap_or_default(),
        ])
    }
}

/// A travel distance between two points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DistanceQuery {
    /// The start's latitude.
    pub from_latitude: f64,
    /// The start's longitude.
    pub from_longitude: f64,
    /// The end's latitude.
    pub to_latitude: f64,
    /// The end's longitude.
    pub to_longitude: f64,
    /// How the route is travelled.
    #[serde(rename = "type")]
    pub kind: DistanceType,
}

impl DistanceQuery {
    /// From `from` to `to`, travelled as `kind`.
    pub fn between(from: Coordinates, to: Coordinates, kind: DistanceType) -> Self {
        Self {
            from_latitude: from.latitude(),
            from_longitude: from.longitude(),
            to_latitude: to.latitude(),
            to_longitude: to.longitude(),
            kind,
        }
    }

    /// The start.
    ///
    /// # Errors
    ///
    /// When it is out of range.
    pub fn from(&self) -> Result<Coordinates, GeolocationError> {
        Coordinates::new(self.from_latitude, self.from_longitude)
    }

    /// The end.
    ///
    /// # Errors
    ///
    /// When it is out of range.
    pub fn to(&self) -> Result<Coordinates, GeolocationError> {
        Coordinates::new(self.to_latitude, self.to_longitude)
    }

    /// The query's part of a cache key, as the PHP twin builds it.
    pub fn cache_key(&self) -> String {
        sha1_hex(&[
            php::float_to_string(self.from_latitude),
            php::float_to_string(self.from_longitude),
            php::float_to_string(self.to_latitude),
            php::float_to_string(self.to_longitude),
            self.kind.as_str().to_owned(),
        ])
    }
}

/// A cached lookup to [`forget`](crate::GeolocationApi::forget).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CachedQuery {
    /// A location lookup.
    Location(GeolocationQuery),
    /// A distance.
    Distance(DistanceQuery),
}

impl CachedQuery {
    /// The query's part of its cache key.
    pub fn cache_key(&self) -> String {
        match self {
            Self::Location(query) => query.cache_key(),
            Self::Distance(query) => query.cache_key(),
        }
    }
}

impl From<GeolocationQuery> for CachedQuery {
    fn from(query: GeolocationQuery) -> Self {
        Self::Location(query)
    }
}

impl From<DistanceQuery> for CachedQuery {
    fn from(query: DistanceQuery) -> Self {
        Self::Distance(query)
    }
}

fn sha1_hex(parts: &[String]) -> String {
    hex::encode(Sha1::digest(parts.join("|").as_bytes()))
}

/// Every origin's distance to every destination.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DistanceMatrixQuery {
    /// The origins.
    pub origins: Vec<Coordinates>,
    /// The destinations.
    pub destinations: Vec<Coordinates>,
    /// How the routes are travelled.
    pub kind: DistanceType,
}

impl DistanceMatrixQuery {
    /// From each of `origins` to each of `destinations`, travelled as `kind`.
    pub fn new(
        origins: impl IntoIterator<Item = Coordinates>,
        destinations: impl IntoIterator<Item = Coordinates>,
        kind: DistanceType,
    ) -> Self {
        Self {
            origins: origins.into_iter().collect(),
            destinations: destinations.into_iter().collect(),
            kind,
        }
    }
}

/// A MaxMind database download: the edition and where to write it, each falling back to the
/// configuration when unset or blank.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DatabaseUpdate {
    /// The edition (`GeoLite2-City`); unset: `MAXMIND_DB_EDITION`.
    pub edition: Option<String>,
    /// The file to write; unset: `MAXMIND_DB_PATH`.
    pub path: Option<String>,
}

impl DatabaseUpdate {
    /// The configured edition and path.
    pub fn new() -> Self {
        Self::default()
    }

    /// With this edition.
    #[must_use]
    pub fn edition(mut self, edition: impl Into<String>) -> Self {
        self.edition = Some(edition.into());
        self
    }

    /// Written to this path.
    #[must_use]
    pub fn path(mut self, path: impl Into<String>) -> Self {
        self.path = Some(path.into());
        self
    }
}
