//! The `geolocation` settings: one section for the pipeline, cache, events and default location,
//! and one per bundled provider, all read from the PHP twin's environment variables.
//!
//! A blank variable (`KEY=`) is not set. A junk value (a timeout of `abc`, an unknown window)
//! stops the application at boot, where the PHP twin throws at the first lookup that reads it.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;
use std::time::Duration;

use http_client_rate_limits_for_rust_laravel::Timespan;
use laravel::config::Section;
use laravel::context::Context;
use package_toolkit_for_rust_laravel::config::{ConfigValueError, Ranged, Secret};

/// The providers this crate ships, in the default pipeline order.
pub const BUNDLED_PROVIDERS: [&str; 6] = [
    "maxmind_database",
    "maxmind_web",
    "ip2location",
    "ipinfo",
    "google",
    "default",
];

/// The pipeline, cache, events and default location (`geolocation.*` in the PHP twin).
#[derive(Clone, Debug, Section)]
pub struct GeolocationConfig {
    /// The providers asked in turn until one answers (`GEOLOCATION_PIPELINE`, comma-separated;
    /// Rust only, PHP configures the array in code). A bundled name missing from
    /// [`providers`](Self::providers) is skipped; an unknown one fails the lookup. An empty
    /// pipeline asks [`providers`](Self::providers) in their order.
    #[env(
        "GEOLOCATION_PIPELINE",
        default = "maxmind_database,maxmind_web,ip2location,ipinfo,google,default"
    )]
    pub pipeline: ProviderNames,

    /// The bundled providers available (`GEOLOCATION_PROVIDERS`, comma-separated; Rust only, the
    /// PHP twin's `providers` map). Trim it to drop a bundled provider from the pipeline.
    /// Custom providers join through [`extend`](crate::GeolocationApi::extend).
    #[env(
        "GEOLOCATION_PROVIDERS",
        default = "maxmind_database,maxmind_web,ip2location,ipinfo,google,default"
    )]
    pub providers: BundledProviders,

    /// Seconds each provider request may take, response body included (`GEOLOCATION_TIMEOUT`).
    #[env("GEOLOCATION_TIMEOUT", default = "5")]
    pub timeout: Ranged<1, 86_400>,

    /// Cache lookups and distances (`GEOLOCATION_CACHE`).
    #[env("GEOLOCATION_CACHE", default = false)]
    pub cache_enabled: bool,

    /// The cache store; unset: the default one (`GEOLOCATION_CACHE_STORE`).
    #[env("GEOLOCATION_CACHE_STORE")]
    pub cache_store: Option<String>,

    /// Seconds a cached answer lives (`GEOLOCATION_CACHE_TTL`).
    #[env("GEOLOCATION_CACHE_TTL", default = "86400")]
    pub cache_ttl: Ranged<1, { i64::MAX }>,

    /// The prefix of every cache key (`GEOLOCATION_CACHE_PREFIX`).
    #[env("GEOLOCATION_CACHE_PREFIX", default = "geolocation")]
    pub cache_prefix: String,

    /// Dispatch `LocationResolved`, `LocationResolutionFailed`, `DistanceResolved` and
    /// `DistanceResolutionFailed` (`GEOLOCATION_EVENTS`).
    #[env("GEOLOCATION_EVENTS", default = true)]
    pub events_enabled: bool,

    /// The default location's one-line address (`GEOLOCATION_DEFAULT_HUMAN_READABLE`).
    #[env("GEOLOCATION_DEFAULT_HUMAN_READABLE", default = "")]
    pub default_human_readable: String,

    /// The default location's street (`GEOLOCATION_DEFAULT_STREET`).
    #[env("GEOLOCATION_DEFAULT_STREET", default = "")]
    pub default_street: String,

    /// The default location's city (`GEOLOCATION_DEFAULT_CITY`).
    #[env("GEOLOCATION_DEFAULT_CITY", default = "")]
    pub default_city: String,

    /// The default location's country code (`GEOLOCATION_DEFAULT_COUNTRY_ISO_CODE`).
    #[env("GEOLOCATION_DEFAULT_COUNTRY_ISO_CODE", default = "")]
    pub default_country: String,

    /// The default location's latitude (`GEOLOCATION_DEFAULT_LATITUDE`, `-90..=90`).
    #[env("GEOLOCATION_DEFAULT_LATITUDE", default = "0")]
    pub default_latitude: Degrees<90>,

    /// The default location's longitude (`GEOLOCATION_DEFAULT_LONGITUDE`, `-180..=180`).
    #[env("GEOLOCATION_DEFAULT_LONGITUDE", default = "0")]
    pub default_longitude: Degrees<180>,
}

impl GeolocationConfig {
    /// The running application's settings; the defaults outside one. Never panics.
    pub fn current() -> Self {
        current_or_default()
    }

    /// Seconds a cached answer lives.
    pub fn cache_ttl(&self) -> Duration {
        Duration::from_secs(u64::try_from(self.cache_ttl.get()).unwrap_or(u64::MAX))
    }

    /// The provider timeout, in seconds.
    pub fn timeout_seconds(&self) -> u64 {
        u64::try_from(self.timeout.get()).unwrap_or(5)
    }
}

/// IPinfo (`geolocation.services.ipinfo`).
#[derive(Clone, Debug, Section)]
pub struct IpInfoConfig {
    /// The API's base URL (`IPINFO_URL`).
    #[env("IPINFO_URL", default = "https://ipinfo.io/")]
    pub url: String,
    /// The token; the anonymous tier works without one (`IPINFO_TOKEN`).
    #[env("IPINFO_TOKEN")]
    pub token: Option<Secret>,
    /// Attempts on a connection failure or a `5xx` (`IPINFO_RETRY_TIMES`).
    #[env("IPINFO_RETRY_TIMES", default = 3)]
    pub retry: u32,
    /// Milliseconds between attempts (`IPINFO_RETRY_DELAY_MS`).
    #[env("IPINFO_RETRY_DELAY_MS", default = 100)]
    pub retry_delay: u64,
    /// Throttle requests (`GEOLOCATION_IPINFO_RATELIMIT_ENABLED`).
    #[env("GEOLOCATION_IPINFO_RATELIMIT_ENABLED", default = true)]
    pub rate_limit_enabled: bool,
    /// Whose budget the requests count against (`GEOLOCATION_RATELIMIT_OWNER`).
    #[env("GEOLOCATION_RATELIMIT_OWNER", default = "app")]
    pub rate_limit_owner: String,
    /// Requests per window (`GEOLOCATION_IPINFO_RATELIMIT`).
    #[env("GEOLOCATION_IPINFO_RATELIMIT", default = "60")]
    pub rate_limit: Ranged<1, { u32::MAX as i64 }>,
    /// The window (`GEOLOCATION_IPINFO_RATELIMIT_PER`: second, minute, hour, day).
    #[env("GEOLOCATION_IPINFO_RATELIMIT_PER", default = Timespan::Minute)]
    pub rate_limit_per: Timespan,
    /// Back off when the API says so (`GEOLOCATION_IPINFO_RATELIMIT_ADAPTIVE`).
    #[env("GEOLOCATION_IPINFO_RATELIMIT_ADAPTIVE", default = true)]
    pub rate_limit_adaptive: bool,
    /// The longest wait for a slot in ms; unset: wait (`GEOLOCATION_IPINFO_RATELIMIT_MAX_WAIT`).
    #[env("GEOLOCATION_IPINFO_RATELIMIT_MAX_WAIT")]
    pub rate_limit_max_wait: Option<u64>,
    /// Random extra wait in ms (`GEOLOCATION_IPINFO_RATELIMIT_JITTER`).
    #[env("GEOLOCATION_IPINFO_RATELIMIT_JITTER")]
    pub rate_limit_jitter: Option<u64>,
}

/// Google: the Geocoding API (addresses, coordinates) and the Routes API (distances)
/// (`geolocation.services.google`).
#[derive(Clone, Debug, Section)]
pub struct GoogleConfig {
    /// The Geocoding API's base URL (`GOOGLE_MAPS_URL`).
    #[env("GOOGLE_MAPS_URL", default = "https://maps.googleapis.com/maps/api")]
    pub url: String,
    /// The Routes API's base URL (`GOOGLE_ROUTES_URL`).
    #[env("GOOGLE_ROUTES_URL", default = "https://routes.googleapis.com")]
    pub routes_url: String,
    /// The API key, with both APIs enabled (`GOOGLE_MAPS_API_KEY`).
    #[env("GOOGLE_MAPS_API_KEY")]
    pub key: Option<Secret>,
    /// Attempts on a connection failure or a `5xx` (`GOOGLE_MAPS_RETRY_TIMES`).
    #[env("GOOGLE_MAPS_RETRY_TIMES", default = 3)]
    pub retry: u32,
    /// Milliseconds between attempts (`GOOGLE_MAPS_RETRY_DELAY_MS`).
    #[env("GOOGLE_MAPS_RETRY_DELAY_MS", default = 100)]
    pub retry_delay: u64,
    /// Throttle requests (`GEOLOCATION_GOOGLE_RATELIMIT_ENABLED`).
    #[env("GEOLOCATION_GOOGLE_RATELIMIT_ENABLED", default = true)]
    pub rate_limit_enabled: bool,
    /// Whose budget the requests count against (`GEOLOCATION_RATELIMIT_OWNER`).
    #[env("GEOLOCATION_RATELIMIT_OWNER", default = "app")]
    pub rate_limit_owner: String,
    /// Requests per window (`GEOLOCATION_GOOGLE_RATELIMIT`).
    #[env("GEOLOCATION_GOOGLE_RATELIMIT", default = "50")]
    pub rate_limit: Ranged<1, { u32::MAX as i64 }>,
    /// The window (`GEOLOCATION_GOOGLE_RATELIMIT_PER`).
    #[env("GEOLOCATION_GOOGLE_RATELIMIT_PER", default = Timespan::Second)]
    pub rate_limit_per: Timespan,
    /// Back off when the API says so (`GEOLOCATION_GOOGLE_RATELIMIT_ADAPTIVE`).
    #[env("GEOLOCATION_GOOGLE_RATELIMIT_ADAPTIVE", default = true)]
    pub rate_limit_adaptive: bool,
    /// The longest wait for a slot in ms (`GEOLOCATION_GOOGLE_RATELIMIT_MAX_WAIT`).
    #[env("GEOLOCATION_GOOGLE_RATELIMIT_MAX_WAIT")]
    pub rate_limit_max_wait: Option<u64>,
    /// Random extra wait in ms (`GEOLOCATION_GOOGLE_RATELIMIT_JITTER`).
    #[env("GEOLOCATION_GOOGLE_RATELIMIT_JITTER")]
    pub rate_limit_jitter: Option<u64>,
}

/// IP2Location.io (`geolocation.services.ip2location`).
#[derive(Clone, Debug, Section)]
pub struct Ip2LocationConfig {
    /// The API's base URL (`IP2LOCATION_URL`).
    #[env("IP2LOCATION_URL", default = "https://api.ip2location.io")]
    pub url: String,
    /// The API key; the keyless tier works without one (`IP2LOCATION_API_KEY`).
    #[env("IP2LOCATION_API_KEY")]
    pub key: Option<Secret>,
    /// Attempts on a connection failure or a `5xx` (`IP2LOCATION_RETRY_TIMES`).
    #[env("IP2LOCATION_RETRY_TIMES", default = 2)]
    pub retry: u32,
    /// Milliseconds between attempts (`IP2LOCATION_RETRY_DELAY_MS`).
    #[env("IP2LOCATION_RETRY_DELAY_MS", default = 100)]
    pub retry_delay: u64,
    /// Throttle requests (`GEOLOCATION_IP2LOCATION_RATELIMIT_ENABLED`).
    #[env("GEOLOCATION_IP2LOCATION_RATELIMIT_ENABLED", default = true)]
    pub rate_limit_enabled: bool,
    /// Whose budget the requests count against (`GEOLOCATION_RATELIMIT_OWNER`).
    #[env("GEOLOCATION_RATELIMIT_OWNER", default = "app")]
    pub rate_limit_owner: String,
    /// Requests per window (`GEOLOCATION_IP2LOCATION_RATELIMIT`).
    #[env("GEOLOCATION_IP2LOCATION_RATELIMIT", default = "60")]
    pub rate_limit: Ranged<1, { u32::MAX as i64 }>,
    /// The window (`GEOLOCATION_IP2LOCATION_RATELIMIT_PER`).
    #[env("GEOLOCATION_IP2LOCATION_RATELIMIT_PER", default = Timespan::Minute)]
    pub rate_limit_per: Timespan,
    /// Back off when the API says so (`GEOLOCATION_IP2LOCATION_RATELIMIT_ADAPTIVE`).
    #[env("GEOLOCATION_IP2LOCATION_RATELIMIT_ADAPTIVE", default = true)]
    pub rate_limit_adaptive: bool,
    /// The longest wait for a slot in ms (`GEOLOCATION_IP2LOCATION_RATELIMIT_MAX_WAIT`).
    #[env("GEOLOCATION_IP2LOCATION_RATELIMIT_MAX_WAIT")]
    pub rate_limit_max_wait: Option<u64>,
    /// Random extra wait in ms (`GEOLOCATION_IP2LOCATION_RATELIMIT_JITTER`).
    #[env("GEOLOCATION_IP2LOCATION_RATELIMIT_JITTER")]
    pub rate_limit_jitter: Option<u64>,
}

/// The MaxMind `GeoIP2` web service (`geolocation.services.maxmind_web`).
#[derive(Clone, Debug, Section)]
pub struct MaxMindWebConfig {
    /// Ask the web service (`MAXMIND_WEB_ENABLED`).
    #[env("MAXMIND_WEB_ENABLED", default = false)]
    pub enabled: bool,
    /// The service's base URL (`MAXMIND_WEB_URL`).
    #[env("MAXMIND_WEB_URL", default = "https://geoip.maxmind.com/geoip/v2.1")]
    pub base_url: String,
    /// The account ID (`MAXMIND_ACCOUNT_ID`).
    #[env("MAXMIND_ACCOUNT_ID")]
    pub account_id: Option<String>,
    /// The license key (`MAXMIND_LICENSE_KEY`).
    #[env("MAXMIND_LICENSE_KEY")]
    pub license_key: Option<Secret>,
    /// The service (`MAXMIND_WEB_SERVICE`: city, country, insights).
    #[env("MAXMIND_WEB_SERVICE", default = MaxMindService::City)]
    pub service: MaxMindService,
    /// Attempts on a connection failure or a `5xx` (`MAXMIND_WEB_RETRY_TIMES`).
    #[env("MAXMIND_WEB_RETRY_TIMES", default = 2)]
    pub retry: u32,
    /// Milliseconds between attempts (`MAXMIND_WEB_RETRY_DELAY_MS`).
    #[env("MAXMIND_WEB_RETRY_DELAY_MS", default = 100)]
    pub retry_delay: u64,
    /// Throttle requests (`GEOLOCATION_MAXMIND_WEB_RATELIMIT_ENABLED`).
    #[env("GEOLOCATION_MAXMIND_WEB_RATELIMIT_ENABLED", default = true)]
    pub rate_limit_enabled: bool,
    /// Whose budget the requests count against (`GEOLOCATION_RATELIMIT_OWNER`).
    #[env("GEOLOCATION_RATELIMIT_OWNER", default = "app")]
    pub rate_limit_owner: String,
    /// Requests per window (`GEOLOCATION_MAXMIND_WEB_RATELIMIT`).
    #[env("GEOLOCATION_MAXMIND_WEB_RATELIMIT", default = "60")]
    pub rate_limit: Ranged<1, { u32::MAX as i64 }>,
    /// The window (`GEOLOCATION_MAXMIND_WEB_RATELIMIT_PER`).
    #[env("GEOLOCATION_MAXMIND_WEB_RATELIMIT_PER", default = Timespan::Minute)]
    pub rate_limit_per: Timespan,
    /// Back off when the service says so (`GEOLOCATION_MAXMIND_WEB_RATELIMIT_ADAPTIVE`).
    #[env("GEOLOCATION_MAXMIND_WEB_RATELIMIT_ADAPTIVE", default = true)]
    pub rate_limit_adaptive: bool,
    /// The longest wait for a slot in ms (`GEOLOCATION_MAXMIND_WEB_RATELIMIT_MAX_WAIT`).
    #[env("GEOLOCATION_MAXMIND_WEB_RATELIMIT_MAX_WAIT")]
    pub rate_limit_max_wait: Option<u64>,
    /// Random extra wait in ms (`GEOLOCATION_MAXMIND_WEB_RATELIMIT_JITTER`).
    #[env("GEOLOCATION_MAXMIND_WEB_RATELIMIT_JITTER")]
    pub rate_limit_jitter: Option<u64>,
}

/// The local MaxMind database (`geolocation.services.maxmind_database`).
#[derive(Clone, Debug, Section)]
pub struct MaxMindDatabaseConfig {
    /// Read the local database (`MAXMIND_DB_ENABLED`).
    #[env("MAXMIND_DB_ENABLED", default = false)]
    pub enabled: bool,
    /// The `.mmdb` file; unset: `storage/app/geolocation/GeoLite2-City.mmdb` (`MAXMIND_DB_PATH`).
    #[env("MAXMIND_DB_PATH")]
    pub path: Option<String>,
    /// The license key the update downloads with (`MAXMIND_LICENSE_KEY`).
    #[env("MAXMIND_LICENSE_KEY")]
    pub license_key: Option<Secret>,
    /// The edition the update downloads (`MAXMIND_DB_EDITION`).
    #[env("MAXMIND_DB_EDITION", default = "GeoLite2-City")]
    pub edition: String,
    /// The download endpoint (`MAXMIND_DB_DOWNLOAD_URL`).
    #[env(
        "MAXMIND_DB_DOWNLOAD_URL",
        default = "https://download.maxmind.com/app/geoip_download"
    )]
    pub download_url: String,
}

impl MaxMindDatabaseConfig {
    /// The database file: [`path`](Self::path), else `storage/app/geolocation/GeoLite2-City.mmdb`
    /// under the application's base path.
    pub fn database_path(&self) -> String {
        match &self.path {
            Some(path) => path.clone(),
            None => storage_path("app/geolocation/GeoLite2-City.mmdb"),
        }
    }
}

fn storage_path(relative: &str) -> String {
    let base = Context::current().map_or_else(|| PathBuf::from("."), |_| laravel::config().app.base_path.clone());
    base.join("storage").join(relative).to_string_lossy().into_owned()
}

/// A service's rate limit, as the PHP twin's `InteractsWithRateLimits` builds it: the budget is
/// keyed `geolocation:{provider}:{owner}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RateLimitSettings {
    /// Throttle at all.
    pub enabled: bool,
    /// Whose budget.
    pub owner: String,
    /// Requests per window.
    pub limit: u32,
    /// The window.
    pub per: Timespan,
    /// Back off when the service says so.
    pub adaptive: bool,
    /// The longest wait for a slot; `None`: wait as long as it takes.
    pub max_wait: Option<Duration>,
    /// Random extra wait.
    pub jitter: Option<Duration>,
}

macro_rules! service_settings {
    ($($section:ty),+ $(,)?) => {
        $(
            impl $section {
                /// The running application's settings; the defaults outside one. Never panics.
                pub fn current() -> Self {
                    current_or_default()
                }

                /// The service's rate limit.
                pub fn rate_limits(&self) -> RateLimitSettings {
                    RateLimitSettings {
                        enabled: self.rate_limit_enabled,
                        owner: self.rate_limit_owner.clone(),
                        limit: u32::try_from(self.rate_limit.get()).unwrap_or(u32::MAX),
                        per: self.rate_limit_per,
                        adaptive: self.rate_limit_adaptive,
                        max_wait: self.rate_limit_max_wait.map(Duration::from_millis),
                        jitter: self.rate_limit_jitter.map(Duration::from_millis),
                    }
                }
            }
        )+
    };
}

service_settings!(IpInfoConfig, GoogleConfig, Ip2LocationConfig, MaxMindWebConfig);

impl MaxMindDatabaseConfig {
    /// The running application's settings; the defaults outside one. Never panics.
    pub fn current() -> Self {
        current_or_default()
    }
}

fn current_or_default<T: Clone + Default + Send + Sync + 'static>() -> T {
    Context::current()
        .and_then(|_| laravel::config().get::<T>().cloned())
        .unwrap_or_default()
}

/// A comma-separated list of provider names, trimmed, blanks dropped.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ProviderNames(pub Vec<String>);

impl ProviderNames {
    /// The names.
    pub fn names(&self) -> &[String] {
        &self.0
    }
}

impl FromStr for ProviderNames {
    type Err = ConfigValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(Self(
            value
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect(),
        ))
    }
}

impl From<&str> for ProviderNames {
    fn from(value: &str) -> Self {
        Self(
            value
                .split(',')
                .map(str::trim)
                .filter(|name| !name.is_empty())
                .map(str::to_owned)
                .collect(),
        )
    }
}

impl fmt::Display for ProviderNames {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0.join(","))
    }
}

/// A comma-separated list of bundled provider names: an unknown one fails to parse, so a typo
/// stops the application at boot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BundledProviders(Vec<String>);

impl BundledProviders {
    /// The names, in the configured order.
    pub fn names(&self) -> &[String] {
        &self.0
    }

    /// Whether `name` is available.
    pub fn contains(&self, name: &str) -> bool {
        self.0.iter().any(|kept| kept == name)
    }

    /// Only these bundled providers.
    ///
    /// # Errors
    ///
    /// When a name isn't a bundled provider.
    pub fn new<I, S>(names: I) -> Result<Self, ConfigValueError>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let names: Vec<String> = names.into_iter().map(Into::into).collect();
        if let Some(unknown) = names.iter().find(|name| !BUNDLED_PROVIDERS.contains(&name.as_str())) {
            return Err(ConfigValueError(format!(
                "[{unknown}] is not a bundled geolocation provider. Use any of: {}",
                BUNDLED_PROVIDERS.join(", ")
            )));
        }
        Ok(Self(names))
    }
}

impl Default for BundledProviders {
    fn default() -> Self {
        Self(BUNDLED_PROVIDERS.iter().map(|name| (*name).to_owned()).collect())
    }
}

impl FromStr for BundledProviders {
    type Err = ConfigValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::new(ProviderNames::from(value).0)
    }
}

impl From<&str> for BundledProviders {
    /// A default written in code.
    ///
    /// # Panics
    ///
    /// When a name isn't bundled: a bad default is a bug in the package.
    fn from(value: &str) -> Self {
        match value.parse() {
            Ok(names) => names,
            Err(error) => panic!("the default `{value}` is invalid: {error}"),
        }
    }
}

impl fmt::Display for BundledProviders {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0.join(","))
    }
}

/// A coordinate setting in degrees, within `-BOUND..=BOUND`: a plain decimal (`48.1486`, `-17`),
/// as the PHP twin accepts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Degrees<const BOUND: u8>(f64);

impl<const BOUND: u8> Degrees<BOUND> {
    /// The value.
    ///
    /// # Errors
    ///
    /// When it is outside `-BOUND..=BOUND` or not a number.
    pub fn new(value: f64) -> Result<Self, ConfigValueError> {
        let bound = f64::from(BOUND);
        if value.is_nan() || value < -bound || value > bound {
            return Err(ConfigValueError(format!(
                "must be a number between -{BOUND} and {BOUND}"
            )));
        }
        Ok(Self(value))
    }

    /// The degrees.
    pub fn get(self) -> f64 {
        self.0
    }
}

impl<const BOUND: u8> FromStr for Degrees<BOUND> {
    type Err = ConfigValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let trimmed = value.trim_matches(|character: char| character.is_ascii_whitespace() || character == '\u{0b}');
        let unsigned = trimmed.strip_prefix('-').unwrap_or(trimmed);
        let (whole, fraction) = unsigned.split_once('.').unwrap_or((unsigned, "1"));
        let plain = !whole.is_empty()
            && whole.bytes().all(|byte| byte.is_ascii_digit())
            && !fraction.is_empty()
            && fraction.bytes().all(|byte| byte.is_ascii_digit());
        let parsed = trimmed.parse::<f64>().ok().filter(|_| plain);
        parsed.map_or_else(
            || {
                Err(ConfigValueError(format!(
                    "must be a number between -{BOUND} and {BOUND}"
                )))
            },
            Self::new,
        )
    }
}

impl<const BOUND: u8> From<&str> for Degrees<BOUND> {
    /// A default written in code.
    ///
    /// # Panics
    ///
    /// When the text isn't a coordinate in range: a bad default is a bug in the package.
    fn from(value: &str) -> Self {
        match value.parse() {
            Ok(degrees) => degrees,
            Err(error) => panic!("the default `{value}` is invalid: {error}"),
        }
    }
}

impl<const BOUND: u8> fmt::Display for Degrees<BOUND> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}", self.0)
    }
}

/// The MaxMind web service to ask.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MaxMindService {
    /// `city`.
    #[default]
    City,
    /// `country`.
    Country,
    /// `insights`.
    Insights,
}

impl MaxMindService {
    /// The path segment: `city`, `country` or `insights`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::City => "city",
            Self::Country => "country",
            Self::Insights => "insights",
        }
    }
}

impl FromStr for MaxMindService {
    type Err = ConfigValueError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "city" => Ok(Self::City),
            "country" => Ok(Self::Country),
            "insights" => Ok(Self::Insights),
            _ => Err(ConfigValueError(format!(
                "[{value}] is not a MaxMind web service. Use one of: city, country, insights"
            ))),
        }
    }
}

impl fmt::Display for MaxMindService {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}
