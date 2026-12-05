//! IP2Location.io: IP lookups.

use std::time::Duration;

use laravel::http::client;
use package_toolkit_for_rust_laravel::async_trait;
use serde_json::Value;

use super::http::{Transport, join, query as build_query, with_query};
use super::{GeolocationProvider, city_region_country, query_ip, timeout, token};
use crate::config::Ip2LocationConfig;
use crate::php;
use crate::{GeolocationError, GeolocationQuery, GeolocationType, Location, ProviderContext};

/// The PHP twin's `IP2LocationProvider`.
pub(crate) struct Ip2Location;

#[async_trait]
impl GeolocationProvider for Ip2Location {
    async fn locate(
        &self,
        query: &GeolocationQuery,
        context: &ProviderContext,
    ) -> Result<Option<Location>, GeolocationError> {
        let Some(ip) = query_ip(query) else { return Ok(None) };
        let config = Ip2LocationConfig::current();
        let key = token(context, config.key.as_ref());
        let transport = Transport {
            provider: context.name(),
            attempts: config.retry,
            delay: Duration::from_millis(config.retry_delay),
            timeout: timeout(context),
            rate_limits: config.rate_limits(),
            // The key rides in the query string, which a transport error may quote.
            secrets: key.iter().cloned().collect(),
        };
        let url = with_query(
            join(&config.url, "/"),
            &build_query(&[("key", key.as_deref()), ("ip", Some(ip))]),
        );
        let reply = transport.send(|| client::get(url.clone()).accept_json()).await?;
        if !reply.successful() {
            return Ok(None);
        }
        let Some(body) = reply.json.as_ref().filter(|body| php::is_array(body)) else {
            return Ok(None);
        };
        if php::key(body, "error").is_some() {
            return Ok(None);
        }
        let location = to_location(body);
        // A private or reserved IP gets HTTP 200 with every field null: no answer, not a place.
        Ok((!location.is_empty()).then_some(location))
    }
}

fn to_location(body: &Value) -> Location {
    let field = |key: &str| -> String {
        php::key(body, key)
            .filter(|value| !php::is_array(value))
            .and_then(php::string_cast)
            .filter(|value| value != "-")
            .unwrap_or_default()
    };
    let coordinate = |key: &str| -> f64 {
        php::key(body, key)
            .filter(|value| php::is_numeric(value))
            .map_or(0.0, php::float_cast)
    };
    let (city, region, country) = (field("city_name"), field("region_name"), field("country_code"));
    Location::new(
        city_region_country(&city, &region, &country),
        "",
        city,
        country,
        coordinate("latitude"),
        coordinate("longitude"),
        GeolocationType::Ip,
    )
    .region(region)
    .postal_code(field("zip_code"))
    .timezone(field("time_zone"))
}
