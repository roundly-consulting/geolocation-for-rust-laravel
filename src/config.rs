use laravel::config::Section;
use package_toolkit_for_rust_laravel::config::Ranged;

/// The package's settings, read from the environment.
#[derive(Clone, Debug, Section)]
pub struct GeolocationConfig {
    /// How many times a greeting may repeat the name (`GEOLOCATION_REPEAT`, 1–5).
    #[env("GEOLOCATION_REPEAT", default = "1")]
    pub repeat: Ranged<1, 5>,
}
