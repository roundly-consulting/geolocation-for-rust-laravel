//! The events the pipeline dispatches when `GEOLOCATION_EVENTS` is on (the default), with the
//! PHP twin's names and payloads. A failure carries its error's message (already redacted), not
//! the error itself, so the event can be queued.

use laravel::event::Event;
use serde::Serialize;

use crate::{Distance, DistanceQuery, GeolocationQuery, Location};

/// A provider resolved a location.
#[derive(Debug, Clone, PartialEq, Serialize, Event)]
pub struct LocationResolved {
    /// What was looked up.
    pub query: GeolocationQuery,
    /// The answer.
    pub location: Location,
    /// The provider that answered.
    pub provider: String,
}

/// No provider resolved a location, or one failed and stopped the pipeline.
#[derive(Debug, Clone, PartialEq, Serialize, Event)]
pub struct LocationResolutionFailed {
    /// What was looked up.
    pub query: GeolocationQuery,
    /// The provider that failed (the last unavailable one when every provider missed), if any.
    pub provider: Option<String>,
    /// Its error's message, if any.
    pub error: Option<String>,
}

/// A provider measured a distance.
#[derive(Debug, Clone, PartialEq, Serialize, Event)]
pub struct DistanceResolved {
    /// What was measured.
    pub query: DistanceQuery,
    /// The answer.
    pub distance: Distance,
    /// The provider that answered.
    pub provider: String,
}

/// No provider measured a distance, or one failed and stopped the pipeline.
#[derive(Debug, Clone, PartialEq, Serialize, Event)]
pub struct DistanceResolutionFailed {
    /// What was measured.
    pub query: DistanceQuery,
    /// The provider that failed (the last unavailable one when every provider missed), if any.
    pub provider: Option<String>,
    /// Its error's message, if any.
    pub error: Option<String>,
}
