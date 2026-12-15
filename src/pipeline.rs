//! The provider pipeline: which providers a call asks, in which order, and how their answers and
//! failures turn into a result and events (the PHP twin's `resolveLocation`/`resolveDistance`).

use std::collections::BTreeMap;
use std::sync::{Arc, RwLock};

use laravel::context::Context;

use crate::config::BUNDLED_PROVIDERS;
use crate::events::{DistanceResolutionFailed, DistanceResolved, LocationResolutionFailed, LocationResolved};
use crate::providers::{DefaultLocation, Google, Ip2Location, IpInfo, MaxMindDatabase, MaxMindWeb};
use crate::{
    Distance, DistanceQuery, GeolocationConfig, GeolocationError, GeolocationProvider, GeolocationQuery, Location,
    Scope,
};

/// The providers an application added with [`extend`](crate::GeolocationApi::extend), shared by
/// the manager and the actions it runs.
#[derive(Default)]
pub(crate) struct Registry {
    extensions: RwLock<BTreeMap<String, Arc<dyn GeolocationProvider>>>,
}

impl std::fmt::Debug for Registry {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<String> = self
            .extensions
            .read()
            .map_or_default(|map| map.keys().cloned().collect());
        formatter.debug_struct("Registry").field("extensions", &names).finish()
    }
}

impl Registry {
    /// Adds (or replaces) a provider under `name`.
    pub(crate) fn extend(&self, name: &str, provider: Arc<dyn GeolocationProvider>) {
        if let Ok(mut extensions) = self.extensions.write() {
            extensions.insert(name.to_owned(), provider);
        }
    }

    /// Every added provider, by name.
    pub(crate) fn extensions(&self) -> Vec<(String, Arc<dyn GeolocationProvider>)> {
        self.extensions.read().map_or_default(|extensions| {
            extensions
                .iter()
                .map(|(name, provider)| (name.clone(), Arc::clone(provider)))
                .collect()
        })
    }

    fn extension(&self, name: &str) -> Option<Arc<dyn GeolocationProvider>> {
        self.extensions
            .read()
            .ok()
            .and_then(|extensions| extensions.get(name).cloned())
    }

    fn has_extension(&self, name: &str) -> bool {
        self.extensions
            .read()
            .is_ok_and(|extensions| extensions.contains_key(name))
    }

    /// Whether `name` is an extension or an available bundled provider.
    pub(crate) fn is_registered(&self, name: &str) -> bool {
        self.has_extension(name) || GeolocationConfig::current().providers.contains(name)
    }

    /// The provider under `name`: an extension first, then an available bundled provider.
    pub(crate) fn resolve(&self, name: &str) -> Result<Arc<dyn GeolocationProvider>, GeolocationError> {
        if let Some(provider) = self.extension(name) {
            return Ok(provider);
        }
        if !GeolocationConfig::current().providers.contains(name) {
            return Err(GeolocationError::UnknownProvider { name: name.to_owned() });
        }
        bundled(name).ok_or_else(|| GeolocationError::UnknownProvider { name: name.to_owned() })
    }

    /// The providers a call asks, in order: the scope's pinned list, else the configured
    /// pipeline. A bundled name the `providers` setting drops is skipped; any other unknown name
    /// fails. When nothing in the pipeline is available, the `providers` order applies.
    pub(crate) fn provider_names(&self, scope: &Scope) -> Result<Vec<String>, GeolocationError> {
        if let Some(pinned) = scope.pinned() {
            return Ok(pinned.to_vec());
        }
        let config = GeolocationConfig::current();
        let mut names = Vec::new();
        for name in config.pipeline.names() {
            if config.providers.contains(name) || self.has_extension(name) {
                names.push(name.clone());
            } else if !BUNDLED_PROVIDERS.contains(&name.as_str()) {
                return Err(GeolocationError::UnknownProvider { name: name.clone() });
            }
        }
        Ok(if names.is_empty() {
            config.providers.names().to_vec()
        } else {
            names
        })
    }
}

fn bundled(name: &str) -> Option<Arc<dyn GeolocationProvider>> {
    Some(match name {
        "maxmind_database" => Arc::new(MaxMindDatabase),
        "maxmind_web" => Arc::new(MaxMindWeb),
        "ip2location" => Arc::new(Ip2Location),
        "ipinfo" => Arc::new(IpInfo),
        "google" => Arc::new(Google),
        "default" => Arc::new(DefaultLocation),
        _ => return None,
    })
}

/// Dispatches `event` when events are on.
async fn dispatch<E: Send + Sync + 'static>(event: E) -> Result<(), GeolocationError> {
    if Context::current().is_none() || !GeolocationConfig::current().events_enabled {
        return Ok(());
    }
    laravel::event::dispatch(event)
        .await
        .map_err(GeolocationError::framework)
}

/// Asks each provider in turn for the location; the first non-empty answer wins.
pub(crate) async fn resolve_location(
    registry: &Registry,
    query: &GeolocationQuery,
    scope: &Scope,
) -> Result<Option<Location>, GeolocationError> {
    let mut last_unavailable: Option<(String, String)> = None;
    for name in registry.provider_names(scope)? {
        let answer = match registry.resolve(&name) {
            Ok(provider) => provider.locate(query, &scope.context(&name)).await,
            Err(error) => Err(error),
        };
        match answer {
            Err(error) if error.is_unavailable() => last_unavailable = Some((name, error.to_string())),
            Err(error) => {
                dispatch(LocationResolutionFailed {
                    query: query.clone(),
                    provider: Some(name),
                    error: Some(error.to_string()),
                })
                .await?;
                return Err(error);
            }
            // An empty location (an IP API's all-null answer for a private IP) is a miss.
            Ok(Some(location)) if !location.is_empty() => {
                dispatch(LocationResolved {
                    query: query.clone(),
                    location: location.clone(),
                    provider: name,
                })
                .await?;
                return Ok(Some(location));
            }
            Ok(_) => {}
        }
    }
    let (provider, error) = last_unavailable.unzip();
    dispatch(LocationResolutionFailed {
        query: query.clone(),
        provider,
        error,
    })
    .await?;
    Ok(None)
}

/// Asks each provider in turn for the distance; the first answer wins.
pub(crate) async fn resolve_distance(
    registry: &Registry,
    query: &DistanceQuery,
    scope: &Scope,
) -> Result<Option<Distance>, GeolocationError> {
    let mut last_unavailable: Option<(String, String)> = None;
    for name in registry.provider_names(scope)? {
        let answer = match registry.resolve(&name) {
            Ok(provider) => provider.distance(query, &scope.context(&name)).await,
            Err(error) => Err(error),
        };
        match answer {
            Err(error) if error.is_unavailable() => last_unavailable = Some((name, error.to_string())),
            Err(error) => {
                dispatch(DistanceResolutionFailed {
                    query: query.clone(),
                    provider: Some(name),
                    error: Some(error.to_string()),
                })
                .await?;
                return Err(error);
            }
            Ok(Some(distance)) => {
                dispatch(DistanceResolved {
                    query: query.clone(),
                    distance: distance.clone(),
                    provider: name,
                })
                .await?;
                return Ok(Some(distance));
            }
            Ok(None) => {}
        }
    }
    let (provider, error) = last_unavailable.unzip();
    dispatch(DistanceResolutionFailed {
        query: query.clone(),
        provider,
        error,
    })
    .await?;
    Ok(None)
}
