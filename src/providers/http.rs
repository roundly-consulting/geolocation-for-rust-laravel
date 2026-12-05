//! The provider requests: the PHP twin's `Http::retry(times, delay, when: transient,
//! throw: false)` inside one rate-limit slot, with a timeout that covers the whole response and a
//! bounded body.

use std::time::Duration;

use futures_util::StreamExt;
use http::HeaderMap;
use http_client_rate_limits_for_rust_laravel::{Limit, RateLimitError, rate_limits};
use laravel::context::Context;
use laravel::http::client::{Error as ClientError, PendingRequest};
use serde_json::Value;

use crate::GeolocationError;
use crate::config::RateLimitSettings;
use crate::php;
use crate::redactor::redact;

/// The largest response body a provider may send. A geolocation answer is a few kilobytes; a
/// bigger body is refused rather than buffered (the PHP twin reads any size).
pub(crate) const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;

/// How one provider sends its requests.
pub(crate) struct Transport<'a> {
    /// The provider's pipeline name, for errors and the rate-limit key.
    pub provider: &'a str,
    /// Attempts on a connection failure or a `5xx` (`0` and `1` both mean one).
    pub attempts: u32,
    /// The pause between attempts.
    pub delay: Duration,
    /// The time one attempt may take, response body included.
    pub timeout: Duration,
    /// The provider's rate limit.
    pub rate_limits: RateLimitSettings,
    /// Every secret the request carries, redacted from any error.
    pub secrets: Vec<String>,
}

/// A provider's answer: its status, headers and decoded body (`None` when the body isn't JSON,
/// as PHP's `$response->json()` is `null`).
#[derive(Debug, Clone)]
pub(crate) struct Reply {
    pub status: u16,
    pub headers: HeaderMap,
    pub json: Option<Value>,
}

impl Reply {
    /// A `2xx` status.
    pub fn successful(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// A `3xx` status (a request that follows no redirects).
    pub fn redirect(&self) -> bool {
        (300..400).contains(&self.status)
    }

    /// A `4xx` or `5xx` status.
    pub fn failed(&self) -> bool {
        self.status >= 400
    }

    /// `$response->json($path)`: the value at `path`, `None` when it is missing or `null`.
    pub fn json_at(&self, path: &str) -> Option<&Value> {
        self.json
            .as_ref()
            .and_then(|json| php::data_get(json, path))
            .filter(|value| !value.is_null())
    }
}

/// Why one attempt got no answer.
enum Failure {
    /// No response (the PHP twin's `ConnectionException`): retried, then the provider is
    /// unavailable.
    Connection(String),
    /// The request itself is invalid (a broken URL, a stray request under a fake).
    Invalid(String),
}

impl Transport<'_> {
    fn secrets(&self) -> Vec<Option<&str>> {
        self.secrets.iter().map(|secret| Some(secret.as_str())).collect()
    }

    /// Sends the request `build` makes (once per attempt), inside one rate-limit slot.
    ///
    /// A connection failure, after the attempts, is [`GeolocationError::ProviderUnavailable`],
    /// with every secret redacted. A `5xx` is retried, then returned like any other status.
    pub async fn send(&self, build: impl Fn() -> PendingRequest + Send + Sync) -> Result<Reply, GeolocationError> {
        if Context::current().is_none() {
            return Err(GeolocationError::NoApplication);
        }
        let outcome = if self.rate_limits.enabled {
            let limiter = self.limiter().await?;
            let outcome = limiter
                .handle(self.attempt_all(&build))
                .await
                .map_err(|error| self.rate_limit_error(error))?;
            if let Ok(reply) = &outcome {
                limiter
                    .adapt(&reply.headers)
                    .await
                    .map_err(|error| self.rate_limit_error(error))?;
            }
            outcome
        } else {
            self.attempt_all(&build).await
        };
        match outcome {
            Ok(reply) => Ok(reply),
            Err(Failure::Connection(reason)) => {
                Err(GeolocationError::unavailable(self.provider, &reason, &self.secrets()))
            }
            Err(Failure::Invalid(reason)) => Err(GeolocationError::Framework(redact(&reason, &self.secrets()))),
        }
    }

    async fn limiter(&self) -> Result<http_client_rate_limits_for_rust_laravel::RateLimit, GeolocationError> {
        let settings = &self.rate_limits;
        let api = rate_limits().await.map_err(|_| {
            GeolocationError::Framework(
                "Geolocation rate limits need HttpClientRateLimitsServiceProvider: register it, or disable the provider's rate limit."
                    .to_owned(),
            )
        })?;
        let mut limiter = api
            .make(Limit::new(settings.limit, settings.per))
            .by(format!("geolocation:{}:{}", self.provider, settings.owner))
            .adaptive(settings.adaptive);
        if let Some(wait) = settings.max_wait {
            limiter = limiter.max_wait(wait);
        }
        if let Some(jitter) = settings.jitter {
            limiter = limiter.jitter(jitter);
        }
        Ok(limiter)
    }

    fn rate_limit_error(&self, error: RateLimitError) -> GeolocationError {
        match error {
            RateLimitError::RateLimitExceeded { delay_ms, .. } => GeolocationError::RateLimitExceeded {
                provider: self.provider.to_owned(),
                retry_after_seconds: u64::try_from(delay_ms.max(0)).unwrap_or(0).div_ceil(1000),
            },
            other => GeolocationError::RateLimits(other),
        }
    }

    async fn attempt_all(&self, build: &(impl Fn() -> PendingRequest + Send + Sync)) -> Result<Reply, Failure> {
        let attempts = self.attempts.max(1);
        let mut attempt = 1;
        loop {
            let outcome = self.attempt(build()).await;
            let transient = match &outcome {
                Ok(reply) => reply.status >= 500,
                Err(Failure::Connection(_)) => true,
                Err(Failure::Invalid(_)) => false,
            };
            if !transient || attempt >= attempts {
                return outcome;
            }
            attempt += 1;
            if !self.delay.is_zero() {
                tokio::time::sleep(self.delay).await;
            }
        }
    }

    async fn attempt(&self, request: PendingRequest) -> Result<Reply, Failure> {
        let url = request.url().map_or_default(|url| url.to_string());
        let read = async {
            let response = request.stream().await.map_err(failure)?;
            let status = response.status().as_u16();
            let headers = response.headers().clone();
            let mut body = Vec::new();
            let mut chunks = response.chunks();
            while let Some(chunk) = chunks.next().await {
                let chunk = chunk.map_err(failure)?;
                if body.len() + chunk.len() > MAX_BODY_BYTES {
                    return Err(Failure::Connection(format!(
                        "the response from {} is larger than {MAX_BODY_BYTES} bytes",
                        strip_query(&url)
                    )));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(Reply {
                status,
                headers,
                json: serde_json::from_slice(&body).ok(),
            })
        };
        match tokio::time::timeout(self.timeout, read).await {
            Ok(outcome) => outcome,
            Err(_) => Err(Failure::Connection(format!(
                "the HTTP request to {} timed out after {} seconds",
                strip_query(&url),
                self.timeout.as_secs()
            ))),
        }
    }
}

fn failure(error: ClientError) -> Failure {
    match error {
        ClientError::Invalid(error) => Failure::Invalid(error.to_string()),
        other => Failure::Connection(other.to_string()),
    }
}

fn strip_query(url: &str) -> &str {
    url.split_once('?').map_or(url, |(base, _)| base)
}

/// `rtrim($base, '/').'/'.ltrim($path, '/')`, as Laravel joins a base URL and a path.
pub(crate) fn join(base: &str, path: &str) -> String {
    format!("{}/{}", base.trim_end_matches('/'), path.trim_start_matches('/'))
}

/// A query string as Laravel builds it (`http_build_query`, RFC 3986): `None` values left out.
pub(crate) fn query(parameters: &[(&str, Option<&str>)]) -> String {
    parameters
        .iter()
        .filter_map(|(key, value)| {
            value.map(|value| format!("{}={}", php::rawurlencode(key), php::rawurlencode(value)))
        })
        .collect::<Vec<_>>()
        .join("&")
}

/// `url` with `query` appended (nothing when the query is empty).
pub(crate) fn with_query(url: String, query: &str) -> String {
    if query.is_empty() {
        url
    } else {
        format!("{url}?{query}")
    }
}
