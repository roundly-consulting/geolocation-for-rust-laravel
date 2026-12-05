use std::sync::Arc;

use http_client_rate_limits_for_rust_laravel::RateLimitsApi;
use laravel::config::{Config, Env};
use laravel::container::{Container, Registrar};
use laravel::embed::Embedded;
use laravel::foundation::ServiceProvider;
use package_toolkit_for_rust_laravel::translation;

use crate::{
    GeolocationApi, GeolocationManager, GoogleConfig, Ip2LocationConfig, IpInfoConfig, MaxMindWebConfig, NAMESPACE,
};

static LANG: Embedded = laravel::embed!("resources/lang");

/// Registers the package: its settings, translations, API and commands.
///
/// At boot it checks that the rate limits the bundled HTTP providers pace their requests with
/// can run: with any provider's limit on, `HttpClientRateLimitsServiceProvider` must be
/// registered too.
#[derive(Debug, Clone, Copy, Default)]
pub struct GeolocationServiceProvider;

impl ServiceProvider for GeolocationServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        package_toolkit_for_rust_laravel::configure(config, env);
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        translation::register(NAMESPACE, &LANG);
        app.instance_as(Arc::new(GeolocationManager::new()) as Arc<dyn GeolocationApi>);
        app.discover(env!("CARGO_CRATE_NAME"));
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let config = app.config();
        let limited = config.section::<IpInfoConfig>().rate_limit_enabled
            || config.section::<GoogleConfig>().rate_limit_enabled
            || config.section::<Ip2LocationConfig>().rate_limit_enabled
            || config.section::<MaxMindWebConfig>().rate_limit_enabled;
        if limited && app.resolve::<dyn RateLimitsApi>().await.is_err() {
            return Err(laravel::Error::msg(
                "geolocation rate limits need HttpClientRateLimitsServiceProvider: register it, or turn the limits off \
                 (GEOLOCATION_<PROVIDER>_RATELIMIT_ENABLED=false)",
            ));
        }
        Ok(())
    }
}
