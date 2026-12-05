//! IPinfo (`ipinfo.io`): IP lookups.

use std::time::Duration;

use laravel::http::client;
use package_toolkit_for_rust_laravel::async_trait;

use super::http::{Transport, join};
use super::{GeolocationProvider, city_region_country, query_ip, timeout, token};
use crate::config::IpInfoConfig;
use crate::php;
use crate::{GeolocationError, GeolocationQuery, GeolocationType, Location, ProviderContext};

/// The PHP twin's `IpInfoProvider`.
pub(crate) struct IpInfo;

#[async_trait]
impl GeolocationProvider for IpInfo {
    async fn locate(
        &self,
        query: &GeolocationQuery,
        context: &ProviderContext,
    ) -> Result<Option<Location>, GeolocationError> {
        let Some(ip) = query_ip(query) else { return Ok(None) };
        let config = IpInfoConfig::current();
        let token = token(context, config.token.as_ref());
        let transport = Transport {
            provider: context.name(),
            attempts: config.retry,
            delay: Duration::from_millis(config.retry_delay),
            timeout: timeout(context),
            rate_limits: config.rate_limits(),
            secrets: token.iter().cloned().collect(),
        };
        let url = join(&config.url, &format!("/{ip}/json"));
        let reply = transport
            .send(|| {
                let request = client::get(url.clone()).accept_json();
                // The anonymous tier works without a token: never send an empty bearer header.
                match &token {
                    Some(token) => request.token(token),
                    None => request,
                }
            })
            .await?;
        if !reply.successful() {
            return Ok(None);
        }
        let field = |key: &str| -> Result<String, GeolocationError> {
            match reply.json_at(key) {
                None => Ok(String::new()),
                Some(value) => php::string_cast(value)
                    .ok_or_else(|| GeolocationError::malformed(context.name(), format!("[{key}] is not a string"))),
            }
        };
        let loc = field("loc")?;
        let mut parts = loc.split(',');
        let (Some(latitude), Some(longitude)) = (parts.next(), parts.next()) else {
            return Ok(None);
        };
        let (city, region, country) = (field("city")?, field("region")?, field("country")?);
        Ok(Some(
            Location::new(
                city_region_country(&city, &region, &country),
                "",
                city,
                country,
                php::float_cast_str(latitude),
                php::float_cast_str(longitude),
                GeolocationType::Ip,
            )
            .region(region)
            .postal_code(field("postal")?)
            .timezone(field("timezone")?),
        ))
    }
}
