//! The MaxMind `GeoIP2` web service: IP lookups.

use std::time::Duration;

use laravel::http::client;
use package_toolkit_for_rust_laravel::async_trait;
use serde_json::Value;

use super::http::{Transport, join};
use super::{GeolocationProvider, query_ip, timeout};
use crate::config::MaxMindWebConfig;
use crate::php;
use crate::{GeolocationError, GeolocationQuery, GeolocationType, Location, ProviderContext};

/// The PHP twin's `MaxMindWebServiceProvider`.
pub(crate) struct MaxMindWeb;

#[async_trait]
impl GeolocationProvider for MaxMindWeb {
    async fn locate(
        &self,
        query: &GeolocationQuery,
        context: &ProviderContext,
    ) -> Result<Option<Location>, GeolocationError> {
        let config = MaxMindWebConfig::current();
        if !config.enabled {
            return Ok(None);
        }
        let Some(ip) = query_ip(query) else { return Ok(None) };
        let license_key = context
            .token()
            .map(str::to_owned)
            .or_else(|| config.license_key.as_ref().map(|key| key.expose().to_owned()))
            .unwrap_or_default();
        let account_id = config.account_id.clone().unwrap_or_default();
        let transport = Transport {
            provider: context.name(),
            attempts: config.retry,
            delay: Duration::from_millis(config.retry_delay),
            timeout: timeout(context),
            rate_limits: config.rate_limits(),
            secrets: vec![license_key.clone()],
        };
        let url = join(&config.base_url, &format!("/{}/{ip}", config.service.as_str()));
        let reply = transport
            .send(|| {
                client::get(url.clone())
                    .basic_auth(&account_id, &license_key)
                    .accept_json()
            })
            .await?;
        if !reply.successful() {
            return Ok(None);
        }
        let Some(body) = reply.json.as_ref().filter(|body| php::is_array(body)) else {
            return Ok(None);
        };
        to_location(body)
            .map(Some)
            .map_err(|reason| GeolocationError::malformed(context.name(), reason))
    }
}

/// A MaxMind record (from the web service or the database) as a location, the PHP twins'
/// `toLocation`. `Err` names a field PHP can't cast (an array where a string belongs).
pub(crate) fn to_location(body: &Value) -> Result<Location, String> {
    let location = section(body, "location");
    let city = english_name(section(body, "city"))?;
    let country = cast(
        section(body, "country").and_then(|country| php::key(country, "iso_code")),
        "country.iso_code",
    )?;
    let postal = cast(
        section(body, "postal").and_then(|postal| php::key(postal, "code")),
        "postal.code",
    )?;
    let first_subdivision = php::key(body, "subdivisions")
        .filter(|subdivisions| php::is_array(subdivisions))
        .and_then(|subdivisions| php::key(subdivisions, "0"))
        .filter(|subdivision| php::is_array(subdivision));
    let region = english_name(first_subdivision)?;
    let coordinate = |key: &str| {
        location
            .and_then(|location| php::key(location, key))
            .map_or(0.0, php::float_cast)
    };
    let timezone = cast(
        location.and_then(|location| php::key(location, "time_zone")),
        "location.time_zone",
    )?;
    Ok(Location::new(
        php::trim(&php::join_filtered(", ", &[&city, &region, &country])),
        "",
        city.clone(),
        country.clone(),
        coordinate("latitude"),
        coordinate("longitude"),
        GeolocationType::Ip,
    )
    .region(region)
    .postal_code(postal)
    .timezone(timezone))
}

/// `$body[$key]` when it is an array.
fn section<'a>(body: &'a Value, key: &str) -> Option<&'a Value> {
    php::key(body, key).filter(|value| php::is_array(value))
}

/// `(string) ($value ?? '')`.
fn cast(value: Option<&Value>, field: &str) -> Result<String, String> {
    value.map_or_else(
        || Ok(String::new()),
        |value| php::string_cast(value).ok_or_else(|| format!("[{field}] is not a string")),
    )
}

/// `names.en` of a section, `''` without one.
fn english_name(section: Option<&Value>) -> Result<String, String> {
    let name = section
        .and_then(|section| php::key(section, "names"))
        .filter(|names| php::is_array(names))
        .and_then(|names| php::key(names, "en"));
    cast(name, "names.en")
}
