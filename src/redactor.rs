//! Keeps provider keys out of error messages.

use std::sync::LazyLock;

use regex::Regex;

use crate::php;

const REDACTED: &str = "[redacted]";

/// The query parameters that carry a credential in a URL a transport error may quote.
static CREDENTIAL_PARAMETER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"([?&](?i-u:key|api_key|license_key|token|access_token)=)[^&\x09-\x0d\x20#]*").ok());

/// `message` with every known secret replaced by `[redacted]` (as written, `rawurlencode`d and
/// `urlencode`d, since a URL in the message may quote it either way), and the value of every
/// `key`, `api_key`, `license_key`, `token` and `access_token` query parameter redacted too, so
/// an unknown credential in a quoted URL never leaks. Blank and absent secrets are skipped.
///
/// ```
/// use geolocation_for_rust_laravel::redact;
///
/// assert_eq!(
///     redact("GET https://x.test/?key=abc&ip=1 failed for a b", &[Some("a b")]),
///     "GET https://x.test/?key=[redacted]&ip=1 failed for [redacted]",
/// );
/// ```
pub fn redact(message: &str, secrets: &[Option<&str>]) -> String {
    let mut message = message.to_owned();
    for secret in secrets.iter().flatten().filter(|secret| !secret.is_empty()) {
        for form in [(*secret).to_owned(), php::rawurlencode(secret), php::urlencode(secret)] {
            message = message.replace(&form, REDACTED);
        }
    }
    match CREDENTIAL_PARAMETER.as_ref() {
        Some(pattern) => pattern.replace_all(&message, format!("${{1}}{REDACTED}")).into_owned(),
        None => message,
    }
}
