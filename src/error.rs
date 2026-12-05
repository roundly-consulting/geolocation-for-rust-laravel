//! The crate's error.
//!
//! The messages are the PHP twin's exception messages, word for word (pinned by the
//! `errors.json` golden). They are operator-facing, so they stay English. Every message that
//! could quote a provider's URL or answer is redacted first ([`redact`](crate::redact)), so a
//! key never reaches a log through one.

use std::time::Duration;

use http_client_rate_limits_for_rust_laravel::RateLimitError;
use package_toolkit_for_rust_laravel::config::ConfigError;
use package_toolkit_for_rust_laravel::retry_after::RetryAfter;

use crate::php;
use crate::redactor::redact;

/// Everything that can go wrong in a lookup, a distance, the database reader or its update.
#[derive(Debug, thiserror::Error, laravel::errors::Status)]
#[non_exhaustive]
pub enum GeolocationError {
    /// A latitude outside `-90..=90`, or not a number.
    #[error("Latitude [{}] is out of the range [-90, 90].", php::float_to_string(*value))]
    #[status(422)]
    InvalidLatitude {
        /// The refused value.
        value: f64,
    },
    /// A longitude outside `-180..=180`, or not a number.
    #[error("Longitude [{}] is out of the range [-180, 180].", php::float_to_string(*value))]
    #[status(422)]
    InvalidLongitude {
        /// The refused value.
        value: f64,
    },
    /// A radius that is not a number.
    #[error("Radius [{}] is not a number.", php::float_to_string(*value))]
    #[status(422)]
    InvalidRadius {
        /// The refused value.
        value: f64,
    },
    /// A provider name no bundled provider and no extension answers to.
    #[error("No geolocation provider is registered under the name [{name}].")]
    #[status(500)]
    UnknownProvider {
        /// The name.
        name: String,
    },
    /// The provider couldn't be reached, or refused the request: the pipeline moves on to the
    /// next provider.
    #[error("Geolocation provider [{provider}] is unavailable: {reason}")]
    #[status(503)]
    ProviderUnavailable {
        /// The provider's name.
        provider: String,
        /// Why, with every secret redacted.
        reason: String,
    },
    /// The provider's rate limit would make the lookup wait longer than its max wait.
    #[error("Rate limit for provider [{provider}] exceeded. Retry in {retry_after_seconds} second(s).")]
    #[status(429)]
    RateLimitExceeded {
        /// The provider's name.
        provider: String,
        /// Whole seconds until a slot frees up (rounded up).
        retry_after_seconds: u64,
    },
    /// The provider answered with something the lookup can't read, where PHP raises a warning
    /// Laravel turns into an exception (a result without coordinates, a number no integer holds).
    #[error("Geolocation provider [{provider}] sent a malformed answer: {reason}")]
    #[status(502)]
    MalformedResponse {
        /// The provider's name.
        provider: String,
        /// What was wrong.
        reason: String,
    },
    /// The MaxMind database file is missing or can't be read (the reader's message).
    #[error("{}", database_unreadable(path.as_deref()))]
    #[status(500)]
    DatabaseUnreadable {
        /// The configured path, if any.
        path: Option<String>,
    },
    /// The MaxMind database hasn't been downloaded yet (the provider's message).
    #[error("{} Download it by configuring a MaxMind account ID and license key, then running: laravel geolocation:db:update", database_missing(path.as_deref()))]
    #[status(500)]
    DatabaseMissing {
        /// The configured path, if any.
        path: Option<String>,
    },
    /// The MaxMind database file is corrupt.
    #[error("The MaxMind database is corrupt: {reason}.")]
    #[status(500)]
    InvalidDatabase {
        /// What is wrong with it.
        reason: String,
    },
    /// The database update has no license key.
    #[error(
        "A MaxMind license key is required. Set MAXMIND_LICENSE_KEY (geolocation.services.maxmind_database.license_key)."
    )]
    #[status(500)]
    MissingLicenseKey,
    /// The database update has nowhere to write.
    #[error(
        "No destination path is configured. Set MAXMIND_DB_PATH (geolocation.services.maxmind_database.path) or pass a path."
    )]
    #[status(500)]
    MissingDestination,
    /// The database download failed.
    #[error("Download failed: {reason}")]
    #[status(502)]
    DownloadFailed {
        /// Why, with the license key redacted.
        reason: String,
    },
    /// The downloaded archive couldn't be unpacked.
    #[error("Could not unpack the database: {reason}")]
    #[status(500)]
    UnpackFailed {
        /// Why.
        reason: String,
    },
    /// A setting the call needs is invalid.
    #[error(transparent)]
    #[status(500)]
    InvalidConfiguration(#[from] ConfigError),
    /// The rate limits crate failed (its store, a released job, a listener).
    #[error(transparent)]
    #[status(503)]
    RateLimits(RateLimitError),
    /// The call needs a running Laravel application (the container, the cache, the HTTP client).
    #[error("Geolocation needs a running Laravel application: call it from a request, job or command.")]
    #[status(500)]
    NoApplication,
    /// The framework failed (the cache, the container, an event listener).
    #[error("{0}")]
    #[status(500)]
    Framework(String),
}

fn database_unreadable(path: Option<&str>) -> String {
    match path {
        None | Some("") => {
            "No MaxMind database path is configured (geolocation.services.maxmind_database.path).".to_owned()
        }
        Some(path) => format!("The MaxMind database at [{path}] does not exist or is not readable."),
    }
}

fn database_missing(path: Option<&str>) -> String {
    match path {
        None | Some("") => {
            "No MaxMind database path is configured (geolocation.services.maxmind_database.path).".to_owned()
        }
        Some(path) => format!("The MaxMind database at [{path}] does not exist."),
    }
}

impl GeolocationError {
    /// The provider couldn't be reached: `cause` with `secrets` redacted.
    pub fn unavailable(provider: &str, cause: &str, secrets: &[Option<&str>]) -> Self {
        Self::ProviderUnavailable {
            provider: provider.to_owned(),
            reason: redact(cause, secrets),
        }
    }

    /// The provider refused the request: `reason` with `secrets` redacted.
    pub fn rejected(provider: &str, reason: &str, secrets: &[Option<&str>]) -> Self {
        Self::unavailable(provider, reason, secrets)
    }

    /// The provider's answer can't be read.
    pub fn malformed(provider: &str, reason: impl Into<String>) -> Self {
        Self::MalformedResponse {
            provider: provider.to_owned(),
            reason: reason.into(),
        }
    }

    /// The database is corrupt: `reason`.
    pub(crate) fn corrupt(reason: impl Into<String>) -> Self {
        Self::InvalidDatabase { reason: reason.into() }
    }

    /// The database ended early.
    pub(crate) fn truncated() -> Self {
        Self::corrupt("unexpected end of file")
    }

    /// Whether the pipeline skips to the next provider on this error.
    pub fn is_unavailable(&self) -> bool {
        matches!(self, Self::ProviderUnavailable { .. })
    }

    /// Whether the update command reports this error and exits with `1` (the PHP twin's
    /// `DatabaseUpdateException`).
    pub fn is_update_failure(&self) -> bool {
        matches!(
            self,
            Self::MissingLicenseKey
                | Self::MissingDestination
                | Self::DownloadFailed { .. }
                | Self::UnpackFailed { .. }
        )
    }

    pub(crate) fn framework(error: impl std::fmt::Display) -> Self {
        Self::Framework(error.to_string())
    }
}

impl From<laravel::Error> for GeolocationError {
    fn from(error: laravel::Error) -> Self {
        Self::framework(error)
    }
}

impl RetryAfter for GeolocationError {
    fn retry_after(&self) -> Option<Duration> {
        match self {
            Self::RateLimitExceeded {
                retry_after_seconds, ..
            } => Some(Duration::from_secs(*retry_after_seconds)),
            Self::RateLimits(error) => error.retry_after(),
            _ => None,
        }
    }
}
