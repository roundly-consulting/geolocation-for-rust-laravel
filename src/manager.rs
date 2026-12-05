use package_toolkit_for_rust_laravel::async_trait;

use crate::actions::Greet;
use crate::{GeolocationApi, GeolocationConfig};

/// The package's API: thin methods that run an action each.
#[derive(Debug, Clone, Copy, Default)]
pub struct GeolocationManager;

#[async_trait]
impl GeolocationApi for GeolocationManager {
    async fn greet(&self, name: &str) -> laravel::Result<String> {
        let config = laravel::config().section::<GeolocationConfig>().clone();
        Ok(Greet::new(config).execute(name))
    }
}
