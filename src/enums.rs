//! The PHP twin's enums, with the same values and labels.

use std::fmt;
use std::str::FromStr;

use enums_for_rust_laravel::Helpers;
use package_toolkit_for_rust_laravel::{locale, translation};
use serde::{Deserialize, Serialize};

/// How a distance is travelled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, Helpers)]
pub enum DistanceType {
    /// On foot (the Routes API's `WALK`).
    Walking,
    /// By car (`DRIVE`, traffic-unaware).
    #[default]
    Driving,
}

impl DistanceType {
    /// The stored value: `Walking` or `Driving`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Walking => "Walking",
            Self::Driving => "Driving",
        }
    }
}

impl fmt::Display for DistanceType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for DistanceType {
    type Err = UnknownValue;

    /// The exact value, as PHP's `DistanceType::tryFrom`.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "Walking" => Ok(Self::Walking),
            "Driving" => Ok(Self::Driving),
            _ => Err(UnknownValue(value.to_owned())),
        }
    }
}

/// Where a location came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Helpers)]
#[helpers(label_with = geolocation_type_label)]
pub enum GeolocationType {
    /// The configured fallback location.
    Default,
    /// An IP lookup.
    #[serde(rename = "IP")]
    Ip,
    /// An address or coordinate lookup (geocoding).
    Geolocation,
}

impl GeolocationType {
    /// The stored value: `Default`, `IP` or `Geolocation`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Default => "Default",
            Self::Ip => "IP",
            Self::Geolocation => "Geolocation",
        }
    }
}

impl fmt::Display for GeolocationType {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

impl FromStr for GeolocationType {
    type Err = UnknownValue;

    /// The exact value, as PHP's `GeolocationType::tryFrom`.
    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "Default" => Ok(Self::Default),
            "IP" => Ok(Self::Ip),
            "Geolocation" => Ok(Self::Geolocation),
            _ => Err(UnknownValue(value.to_owned())),
        }
    }
}

/// The PHP twin's `readable()`: `IP` stays `IP` (a headline would split it), the others are their
/// value; each through the application's JSON lines, so a host can translate them.
#[allow(clippy::trivially_copy_pass_by_ref)] // `label_with` functions take `&Self`
fn geolocation_type_label(case: &GeolocationType) -> String {
    let text = case.as_str();
    translation::get_in(&locale::current(), text).unwrap_or_else(|| text.to_owned())
}

/// A value no case of the enum has.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("[{0}] is not a known value.")]
pub struct UnknownValue(pub String);
