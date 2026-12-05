//! Per-call provider choices and overrides.

use std::collections::BTreeMap;
use std::fmt;

use package_toolkit_for_rust_laravel::config::Secret;

/// What one call runs with: an explicit provider list instead of the pipeline, a shared timeout,
/// and per-provider settings (a token, a timeout, custom values).
///
/// A scope is a value the call carries, never shared state: nothing it sets leaks into later
/// calls, other tasks or queued jobs. A scoped call is never cached (PHP twin: any override
/// bypasses the cache).
#[derive(Debug, Clone, Default)]
pub struct Scope {
    only: Option<Vec<String>>,
    timeout: Option<u64>,
    providers: BTreeMap<String, ProviderSettings>,
}

impl Scope {
    /// The default scope: the configured pipeline, no overrides.
    pub fn new() -> Self {
        Self::default()
    }

    /// Ask exactly these providers, in this order, instead of the pipeline.
    #[must_use]
    pub fn only<I, S>(mut self, providers: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.only = Some(providers.into_iter().map(Into::into).collect());
        self
    }

    /// Every provider's timeout, in seconds.
    #[must_use]
    pub fn timeout(mut self, seconds: u64) -> Self {
        self.timeout = Some(seconds);
        self
    }

    /// Settings for one provider, merged over any it has (a later value wins).
    #[must_use]
    pub fn configure(mut self, provider: impl Into<String>, settings: ProviderSettings) -> Self {
        let entry = self.providers.entry(provider.into()).or_default();
        entry.merge(settings);
        self
    }

    /// The provider list, when the scope pins one.
    pub fn pinned(&self) -> Option<&[String]> {
        self.only.as_deref()
    }

    /// Whether the scope changes nothing (only then is a lookup cached).
    pub fn is_default(&self) -> bool {
        self.only.is_none() && self.timeout.is_none() && self.providers.is_empty()
    }

    /// What `provider` runs with: its own settings over the shared ones.
    pub fn context(&self, provider: &str) -> ProviderContext {
        let own = self.providers.get(provider);
        ProviderContext {
            name: provider.to_owned(),
            token: own.and_then(|settings| settings.token.clone()),
            timeout: own.and_then(|settings| settings.timeout).or(self.timeout),
            values: own.map_or_default(|settings| settings.values.clone()),
        }
    }

    /// Every timeout the scope sets, shared and per provider.
    pub(crate) fn timeouts(&self) -> impl Iterator<Item = u64> + '_ {
        self.timeout
            .into_iter()
            .chain(self.providers.values().filter_map(|settings| settings.timeout))
    }
}

/// One provider's overrides: the token or key it authenticates with, its timeout, and custom
/// values a custom provider reads with [`ProviderContext::value`].
#[derive(Clone, Default)]
pub struct ProviderSettings {
    token: Option<Secret>,
    timeout: Option<u64>,
    values: BTreeMap<String, String>,
}

impl ProviderSettings {
    /// No overrides.
    pub fn new() -> Self {
        Self::default()
    }

    /// The token, key or license key the provider authenticates with.
    #[must_use]
    pub fn token(mut self, token: impl Into<String>) -> Self {
        self.token = Some(Secret::new(token));
        self
    }

    /// The provider's timeout, in seconds.
    #[must_use]
    pub fn timeout(mut self, seconds: u64) -> Self {
        self.timeout = Some(seconds);
        self
    }

    /// A custom value.
    #[must_use]
    pub fn value(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.values.insert(key.into(), value.into());
        self
    }

    fn merge(&mut self, other: Self) {
        if other.token.is_some() {
            self.token = other.token;
        }
        if other.timeout.is_some() {
            self.timeout = other.timeout;
        }
        self.values.extend(other.values);
    }
}

impl fmt::Debug for ProviderSettings {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProviderSettings")
            .field("token", &self.token)
            .field("timeout", &self.timeout)
            .field("values", &self.values.keys().collect::<Vec<_>>())
            .finish()
    }
}

/// What a provider runs with in one call: its name and the call's overrides for it.
#[derive(Clone, Default)]
pub struct ProviderContext {
    name: String,
    token: Option<Secret>,
    timeout: Option<u64>,
    values: BTreeMap<String, String>,
}

impl ProviderContext {
    /// A context without overrides, for calling a provider directly.
    pub fn named(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// The provider's name in the pipeline.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The overriding token or key, if the call sets one (a blank one doesn't count).
    pub fn token(&self) -> Option<&str> {
        self.token
            .as_ref()
            .map(Secret::expose)
            .filter(|token| !token.is_empty())
    }

    /// The overriding timeout in seconds, if the call sets one.
    pub fn timeout(&self) -> Option<u64> {
        self.timeout
    }

    /// A custom value the call sets.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }
}

impl fmt::Debug for ProviderContext {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ProviderContext")
            .field("name", &self.name)
            .field("token", &self.token)
            .field("timeout", &self.timeout)
            .field("values", &self.values.keys().collect::<Vec<_>>())
            .finish()
    }
}
