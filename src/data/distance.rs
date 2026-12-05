//! A travel distance, and a grid of them.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::php::{self, JsonFlags};
use crate::{Coordinates, DistanceType};

/// A route's length and duration, as a provider measured it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Distance {
    /// The length in words (`133 km`).
    pub human_readable_distance: String,
    /// The length in meters.
    pub distance_in_meters: i64,
    /// The duration in words (`1 hour 30 mins`).
    pub human_readable_duration: String,
    /// The duration in seconds.
    pub duration_in_seconds: i64,
    /// How the route is travelled.
    #[serde(rename = "type")]
    pub kind: DistanceType,
}

impl Distance {
    /// The PHP twin's `toArray()`.
    pub fn to_value(&self) -> Value {
        serde_json::json!({
            "humanReadableDistance": self.human_readable_distance,
            "distanceInMeters": self.distance_in_meters,
            "humanReadableDuration": self.human_readable_duration,
            "durationInSeconds": self.duration_in_seconds,
            "type": self.kind.as_str(),
        })
    }

    /// The bytes PHP's `json_encode($distance)` writes.
    pub fn to_json(&self) -> String {
        php::json_encode(&self.to_value(), JsonFlags::default())
    }

    /// A distance read back from its JSON form (a cache entry), the PHP twin's `tryFromArray`:
    /// string texts, integer numbers, a known `type`; `None` otherwise.
    pub fn from_value(payload: &Value) -> Option<Self> {
        let Value::Object(map) = payload else { return None };
        let kind = map.get("type")?.as_str()?.parse::<DistanceType>().ok()?;
        Some(Self {
            human_readable_distance: map.get("humanReadableDistance")?.as_str()?.to_owned(),
            distance_in_meters: php::as_php_int(map.get("distanceInMeters")?)?,
            human_readable_duration: map.get("humanReadableDuration")?.as_str()?.to_owned(),
            duration_in_seconds: php::as_php_int(map.get("durationInSeconds")?)?,
            kind,
        })
    }
}

/// Distances from every origin to every destination: `rows[origin][destination]`, `None` where
/// no route was found (or no provider serves matrices, when `rows` is empty).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DistanceMatrix {
    /// The origins, in the order asked.
    pub origins: Vec<Coordinates>,
    /// The destinations, in the order asked.
    pub destinations: Vec<Coordinates>,
    /// One row per origin, one cell per destination.
    pub rows: Vec<Vec<Option<Distance>>>,
}

impl DistanceMatrix {
    /// The distance from origin `origin` to destination `destination`, if one was found.
    pub fn get(&self, origin: usize, destination: usize) -> Option<&Distance> {
        self.rows.get(origin)?.get(destination)?.as_ref()
    }
}
