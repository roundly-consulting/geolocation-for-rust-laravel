//! A point on the globe, and the spherical geometry around it.

use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::Value;

use crate::GeolocationError;
use crate::php::{self, JsonFlags};

/// The mean Earth radius the PHP twin measures with, in meters.
const EARTH_RADIUS_METERS: f64 = 6_371_000.0;

/// A latitude and longitude in degrees, checked on the way in: a latitude outside `-90..=90`, a
/// longitude outside `-180..=180`, or either not a number, is refused.
///
/// Every computation is the PHP twin's arithmetic, step for step (the `geometry.json` golden pins
/// them), and the JSON form is the PHP twin's `json_encode` output (`48`, `1.0e-5`).
///
/// ```
/// use geolocation_for_rust_laravel::Coordinates;
///
/// let bratislava = Coordinates::new(48.1486, 17.1077)?;
/// let prague = Coordinates::new(50.0755, 14.4378)?;
///
/// assert!((bratislava.distance_to(&prague) - 290_000.0).abs() < 10_000.0);
/// assert!(bratislava.near(&prague, 300.0));
/// assert_eq!(bratislava.to_json(), r#"{"latitude":48.1486,"longitude":17.1077}"#);
/// # Ok::<(), geolocation_for_rust_laravel::GeolocationError>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Coordinates {
    latitude: f64,
    longitude: f64,
}

impl Coordinates {
    /// The point, or [`GeolocationError::InvalidLatitude`] / [`GeolocationError::InvalidLongitude`].
    pub fn new(latitude: f64, longitude: f64) -> Result<Self, GeolocationError> {
        // NaN fails every comparison, so the range checks alone would let it through.
        if latitude.is_nan() || !(-90.0..=90.0).contains(&latitude) {
            return Err(GeolocationError::InvalidLatitude { value: latitude });
        }
        if longitude.is_nan() || !(-180.0..=180.0).contains(&longitude) {
            return Err(GeolocationError::InvalidLongitude { value: longitude });
        }
        Ok(Self { latitude, longitude })
    }

    /// The latitude in degrees.
    pub fn latitude(&self) -> f64 {
        self.latitude
    }

    /// The longitude in degrees.
    pub fn longitude(&self) -> f64 {
        self.longitude
    }

    /// The great-circle (haversine) distance to `other`, in meters.
    pub fn distance_to(&self, other: &Self) -> f64 {
        let lat_from = deg2rad(self.latitude);
        let lat_to = deg2rad(other.latitude);
        let lat_delta = deg2rad(other.latitude - self.latitude);
        let lon_delta = deg2rad(other.longitude - self.longitude);
        let half_lat = (lat_delta / 2.0).sin();
        let half_lon = (lon_delta / 2.0).sin();
        // PHP's `cos * cos * sin ** 2` squares first.
        let a = half_lat * half_lat + lat_from.cos() * lat_to.cos() * (half_lon * half_lon);
        EARTH_RADIUS_METERS * 2.0 * php_min(1.0, a.sqrt()).asin()
    }

    /// Whether `other` lies within `radius_km` kilometers.
    pub fn near(&self, other: &Self, radius_km: f64) -> bool {
        self.distance_to(other) <= radius_km * 1000.0
    }

    /// Whether the point lies inside the polygon (fewer than three vertices: never). The ring may
    /// cross the antimeridian: each vertex is unwrapped to the nearest turn of the one before it.
    pub fn within(&self, polygon: &[Self]) -> bool {
        if polygon.len() < 3 {
            return false;
        }
        let mut ring = Vec::with_capacity(polygon.len());
        let mut previous: Option<f64> = None;
        for vertex in polygon {
            let longitude = previous.map_or(vertex.longitude, |reference| nearest_turn(vertex.longitude, reference));
            ring.push((vertex.latitude, longitude));
            previous = Some(longitude);
        }
        // The unwrapped ring may sit up to one turn east or west of the point's longitude.
        [0.0, 360.0, -360.0]
            .into_iter()
            .any(|shift| inside_ring(&ring, self.latitude, self.longitude + shift))
    }

    /// The initial bearing towards `other`, in degrees clockwise from north (`0 ..< 360`).
    pub fn bearing_to(&self, other: &Self) -> f64 {
        let lat_from = deg2rad(self.latitude);
        let lat_to = deg2rad(other.latitude);
        let lon_delta = deg2rad(other.longitude - self.longitude);
        let y = lon_delta.sin() * lat_to.cos();
        let x = lat_from.cos() * lat_to.sin() - lat_from.sin() * lat_to.cos() * lon_delta.cos();
        (rad2deg(y.atan2(x)) + 360.0) % 360.0
    }

    /// The point halfway along the great circle to `other`.
    #[must_use]
    pub fn midpoint_to(&self, other: &Self) -> Self {
        let lat_from = deg2rad(self.latitude);
        let lat_to = deg2rad(other.latitude);
        let lon_from = deg2rad(self.longitude);
        let lon_delta = deg2rad(other.longitude - self.longitude);
        let bx = lat_to.cos() * lon_delta.cos();
        let by = lat_to.cos() * lon_delta.sin();
        let east = lat_from.cos() + bx;
        let lat_mid = (lat_from.sin() + lat_to.sin()).atan2((east * east + by * by).sqrt());
        let lon_mid = lon_from + by.atan2(east);
        Self {
            latitude: php_max(-90.0, php_min(90.0, rad2deg(lat_mid))),
            longitude: normalise_longitude(rad2deg(lon_mid)),
        }
    }

    /// The smallest latitude/longitude box holding the circle of `radius_km` around the point
    /// (a negative radius is zero). Near the antimeridian the box wraps (its south-west longitude
    /// is east of its north-east one); a circle reaching a pole spans every longitude.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::InvalidRadius`] when the radius is not a number.
    pub fn bounding_box(&self, radius_km: f64) -> Result<BoundingBox, GeolocationError> {
        if radius_km.is_nan() {
            return Err(GeolocationError::InvalidRadius { value: radius_km });
        }
        let angular = php_max(0.0, radius_km * 1000.0) / EARTH_RADIUS_METERS;
        let latitude = deg2rad(self.latitude);
        let min_latitude = latitude - angular;
        let max_latitude = latitude + angular;
        if min_latitude > -std::f64::consts::FRAC_PI_2 && max_latitude < std::f64::consts::FRAC_PI_2 {
            // The circle's widest longitude reach: asin(sin r / cos φ), not r / cos φ.
            let ratio = angular.sin() / latitude.cos();
            if ratio < 1.0 {
                let lon_delta = rad2deg(ratio.asin());
                return Ok(BoundingBox {
                    south_west: Self {
                        latitude: rad2deg(min_latitude),
                        longitude: normalise_longitude(self.longitude - lon_delta),
                    },
                    north_east: Self {
                        latitude: rad2deg(max_latitude),
                        longitude: normalise_longitude(self.longitude + lon_delta),
                    },
                });
            }
        }
        // The circle reaches a pole: it contains every longitude up there.
        Ok(BoundingBox {
            south_west: Self {
                latitude: php_max(-90.0, rad2deg(min_latitude)),
                longitude: -180.0,
            },
            north_east: Self {
                latitude: php_min(90.0, rad2deg(max_latitude)),
                longitude: 180.0,
            },
        })
    }

    /// `{"latitude": …, "longitude": …}`, the PHP twin's `toArray()`.
    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "latitude": php::float_value(self.latitude),
            "longitude": php::float_value(self.longitude),
        })
    }

    /// The bytes PHP's `json_encode($coordinates)` writes.
    pub fn to_json(&self) -> String {
        php::json_encode(&self.to_value(), JsonFlags::default())
    }
}

impl Serialize for Coordinates {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Wire {
            #[serde(serialize_with = "php_float")]
            latitude: f64,
            #[serde(serialize_with = "php_float")]
            longitude: f64,
        }
        Wire {
            latitude: self.latitude,
            longitude: self.longitude,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Coordinates {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Wire {
            latitude: f64,
            longitude: f64,
        }
        let wire = Wire::deserialize(deserializer)?;
        Self::new(wire.latitude, wire.longitude).map_err(D::Error::custom)
    }
}

/// A latitude/longitude box: its south-west and north-east corners. Its JSON form is the PHP
/// twin's `toArray()` (`minLatitude`, `minLongitude`, `maxLatitude`, `maxLongitude`), both ways.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BoundingBox {
    /// The south-west corner (minimum latitude and longitude).
    pub south_west: Coordinates,
    /// The north-east corner (maximum latitude and longitude).
    pub north_east: Coordinates,
}

impl BoundingBox {
    /// Whether `point` lies in the box, wrapping across the antimeridian when the box does.
    pub fn contains(&self, point: &Coordinates) -> bool {
        if point.latitude < self.south_west.latitude || point.latitude > self.north_east.latitude {
            return false;
        }
        if self.crosses_antimeridian() {
            return point.longitude >= self.south_west.longitude || point.longitude <= self.north_east.longitude;
        }
        point.longitude >= self.south_west.longitude && point.longitude <= self.north_east.longitude
    }

    /// Whether the box wraps across the antimeridian (its west edge is east of its east edge).
    pub fn crosses_antimeridian(&self) -> bool {
        self.south_west.longitude > self.north_east.longitude
    }

    /// `{"minLatitude", "minLongitude", "maxLatitude", "maxLongitude"}`, the PHP twin's
    /// `toArray()`.
    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "minLatitude": php::float_value(self.south_west.latitude),
            "minLongitude": php::float_value(self.south_west.longitude),
            "maxLatitude": php::float_value(self.north_east.latitude),
            "maxLongitude": php::float_value(self.north_east.longitude),
        })
    }

    /// The bytes PHP's `json_encode($box)` writes.
    pub fn to_json(&self) -> String {
        php::json_encode(&self.to_value(), JsonFlags::default())
    }
}

impl Serialize for BoundingBox {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Wire {
            #[serde(serialize_with = "php_float")]
            min_latitude: f64,
            #[serde(serialize_with = "php_float")]
            min_longitude: f64,
            #[serde(serialize_with = "php_float")]
            max_latitude: f64,
            #[serde(serialize_with = "php_float")]
            max_longitude: f64,
        }
        Wire {
            min_latitude: self.south_west.latitude,
            min_longitude: self.south_west.longitude,
            max_latitude: self.north_east.latitude,
            max_longitude: self.north_east.longitude,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for BoundingBox {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Wire {
            min_latitude: f64,
            min_longitude: f64,
            max_latitude: f64,
            max_longitude: f64,
        }
        let wire = Wire::deserialize(deserializer)?;
        Ok(Self {
            south_west: Coordinates::new(wire.min_latitude, wire.min_longitude).map_err(D::Error::custom)?,
            north_east: Coordinates::new(wire.max_latitude, wire.max_longitude).map_err(D::Error::custom)?,
        })
    }
}

/// A float serialized as PHP's `json_encode` writes it (`48`, `1.0e-5`). A value that isn't
/// finite fails, as `json_encode` does.
#[allow(clippy::trivially_copy_pass_by_ref)] // `serialize_with` passes a reference
pub(crate) fn php_float<S: Serializer>(value: &f64, serializer: S) -> Result<S::Ok, S::Error> {
    use serde::ser::Error as _;
    if !value.is_finite() {
        return Err(S::Error::custom(format!(
            "{} can't be written as JSON",
            php::float_to_string(*value)
        )));
    }
    serde_json::value::RawValue::from_string(php::json_float(*value))
        .map_err(S::Error::custom)?
        .serialize(serializer)
}

/// PHP's `deg2rad`.
fn deg2rad(degrees: f64) -> f64 {
    degrees / 180.0 * std::f64::consts::PI
}

/// PHP's `rad2deg`.
fn rad2deg(radians: f64) -> f64 {
    radians / std::f64::consts::PI * 180.0
}

/// PHP's `max($a, $b)`: the first unless the second is greater.
fn php_max(first: f64, second: f64) -> f64 {
    if second > first { second } else { first }
}

/// PHP's `min($a, $b)`: the first unless the second is smaller.
fn php_min(first: f64, second: f64) -> f64 {
    if second < first { second } else { first }
}

fn normalise_longitude(longitude: f64) -> f64 {
    if (-180.0..=180.0).contains(&longitude) {
        return longitude;
    }
    ((longitude + 180.0) % 360.0 + 360.0) % 360.0 - 180.0
}

fn nearest_turn(mut longitude: f64, reference: f64) -> f64 {
    while longitude - reference > 180.0 {
        longitude -= 360.0;
    }
    while longitude - reference < -180.0 {
        longitude += 360.0;
    }
    longitude
}

fn inside_ring(ring: &[(f64, f64)], latitude: f64, longitude: f64) -> bool {
    let mut inside = false;
    let mut previous = ring.len() - 1;
    for (current, &(yi, xi)) in ring.iter().enumerate() {
        let (yj, xj) = ring[previous];
        let intersects =
            ((yi > latitude) != (yj > latitude)) && (longitude < (xj - xi) * (latitude - yi) / (yj - yi) + xi);
        if intersects {
            inside = !inside;
        }
        previous = current;
    }
    inside
}
