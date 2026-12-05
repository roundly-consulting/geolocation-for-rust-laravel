//! A resolved place.

use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use crate::data::coordinates::php_float;
use crate::php::{self, JsonFlags};
use crate::{Coordinates, GeolocationError, GeolocationType};

/// A place a provider resolved: its address parts, coordinates and where it came from.
///
/// The JSON form has the PHP twin's keys and order (`humanReadable`, `street`, `city`,
/// `region`, `postalCode`, `countryIsoCode`, `latitude`, `longitude`, `timezone`, `type`), and
/// [`to_json`](Self::to_json) writes exactly what PHP's `json_encode($location)` writes.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Location {
    /// The whole address in one line.
    pub human_readable: String,
    /// The street.
    pub street: String,
    /// The city.
    pub city: String,
    /// The ISO 3166-1 alpha-2 country code.
    pub country_iso_code: String,
    /// The latitude in degrees.
    pub latitude: f64,
    /// The longitude in degrees.
    pub longitude: f64,
    /// Where the location came from.
    #[serde(rename = "type")]
    pub kind: GeolocationType,
    /// The region (state, county).
    pub region: String,
    /// The postal code.
    pub postal_code: String,
    /// The IANA time zone, when the provider knows it.
    pub timezone: String,
}

impl Location {
    /// A location with the required parts; region, postal code and time zone empty.
    pub fn new(
        human_readable: impl Into<String>,
        street: impl Into<String>,
        city: impl Into<String>,
        country_iso_code: impl Into<String>,
        latitude: f64,
        longitude: f64,
        kind: GeolocationType,
    ) -> Self {
        Self {
            human_readable: human_readable.into(),
            street: street.into(),
            city: city.into(),
            country_iso_code: country_iso_code.into(),
            latitude,
            longitude,
            kind,
            region: String::new(),
            postal_code: String::new(),
            timezone: String::new(),
        }
    }

    /// With the region.
    #[must_use]
    pub fn region(mut self, region: impl Into<String>) -> Self {
        self.region = region.into();
        self
    }

    /// With the postal code.
    #[must_use]
    pub fn postal_code(mut self, postal_code: impl Into<String>) -> Self {
        self.postal_code = postal_code.into();
        self
    }

    /// With the time zone.
    #[must_use]
    pub fn timezone(mut self, timezone: impl Into<String>) -> Self {
        self.timezone = timezone.into();
        self
    }

    /// The location's coordinates.
    ///
    /// # Errors
    ///
    /// When a provider answered with a latitude or longitude out of range.
    pub fn coordinates(&self) -> Result<Coordinates, GeolocationError> {
        Coordinates::new(self.latitude, self.longitude)
    }

    /// Whether the location says nothing: no address part and `0, 0` (an IP API's answer for a
    /// private address). The pipeline treats it as a miss.
    pub fn is_empty(&self) -> bool {
        let parts = [
            self.human_readable.as_str(),
            &self.street,
            &self.city,
            &self.region,
            &self.postal_code,
            &self.country_iso_code,
        ]
        .concat();
        php::trim(&parts).is_empty() && self.latitude == 0.0 && self.longitude == 0.0
    }

    /// The PHP twin's `toArray()`, floats as numbers.
    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "humanReadable": self.human_readable,
            "street": self.street,
            "city": self.city,
            "region": self.region,
            "postalCode": self.postal_code,
            "countryIsoCode": self.country_iso_code,
            "latitude": php::float_value(self.latitude),
            "longitude": php::float_value(self.longitude),
            "timezone": self.timezone,
            "type": self.kind.as_str(),
        })
    }

    /// The bytes PHP's `json_encode($location)` writes (unicode and slashes escaped).
    pub fn to_json(&self) -> String {
        php::json_encode(&self.to_value(), JsonFlags::default())
    }

    /// The bytes `json_encode($location, JSON_PRETTY_PRINT | JSON_UNESCAPED_SLASHES)` writes
    /// (`geolocation:locate --json`).
    pub fn to_json_pretty(&self) -> String {
        php::json_encode(
            &self.to_value(),
            JsonFlags {
                pretty: true,
                unescaped_slashes: true,
                unescaped_unicode: false,
            },
        )
    }

    /// A location read back from its JSON form (a cache entry), the PHP twin's `tryFromArray`:
    /// every string part a string, a known `type`, numeric coordinates; `None` otherwise.
    pub fn from_value(payload: &Value) -> Option<Self> {
        let Value::Object(map) = payload else { return None };
        let text = |key: &str| map.get(key).and_then(Value::as_str).map(str::to_owned);
        let kind = text("type")?.parse::<GeolocationType>().ok()?;
        let human_readable = text("humanReadable")?;
        let (street, city, country, region, postal, timezone) = (
            text("street")?,
            text("city")?,
            text("countryIsoCode")?,
            text("region")?,
            text("postalCode")?,
            text("timezone")?,
        );
        let latitude = map.get("latitude").filter(|value| php::is_numeric(value))?;
        let longitude = map.get("longitude").filter(|value| php::is_numeric(value))?;
        Some(Self {
            human_readable,
            street,
            city,
            country_iso_code: country,
            latitude: php::float_cast(latitude),
            longitude: php::float_cast(longitude),
            kind,
            region,
            postal_code: postal,
            timezone,
        })
    }
}

impl Serialize for Location {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(rename_all = "camelCase")]
        struct Wire<'a> {
            human_readable: &'a str,
            street: &'a str,
            city: &'a str,
            region: &'a str,
            postal_code: &'a str,
            country_iso_code: &'a str,
            #[serde(serialize_with = "php_float")]
            latitude: f64,
            #[serde(serialize_with = "php_float")]
            longitude: f64,
            timezone: &'a str,
            #[serde(rename = "type")]
            kind: &'static str,
        }
        Wire {
            human_readable: &self.human_readable,
            street: &self.street,
            city: &self.city,
            region: &self.region,
            postal_code: &self.postal_code,
            country_iso_code: &self.country_iso_code,
            latitude: self.latitude,
            longitude: self.longitude,
            timezone: &self.timezone,
            kind: self.kind.as_str(),
        }
        .serialize(serializer)
    }
}
