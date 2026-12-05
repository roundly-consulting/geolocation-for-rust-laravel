//! The `ValidCoordinates` validation rule (the PHP twin's `Rule::coordinates()`).

use laravel::validation::InputValue;
use laravel::validation::{Field, RuleError, ValidationRule};
use package_toolkit_for_rust_laravel::translation;

use crate::php;

/// The field holds a latitude/longitude pair in range: `"48.1,17.1"` (spaces allowed), a list
/// `[48.1, 17.1]`, or an object with `latitude`/`lat` and `longitude`/`lng`/`lon`; each half a
/// number or a numeric string. It rejects with `geolocation::validation.coordinates`.
///
/// ```ignore
/// #[laravel::input(anyone)]
/// pub struct StoreBranch {
///     #[validate(required, ValidCoordinates)]
///     position: serde_json::Value,
/// }
/// ```
#[derive(Debug, Clone, Copy, Default)]
pub struct ValidCoordinates;

impl ValidCoordinates {
    /// Whether `value` holds coordinates in range.
    pub fn passes(value: Option<&InputValue>) -> bool {
        let (Some(latitude), Some(longitude)) = extract(value) else {
            return false;
        };
        let (Some(latitude), Some(longitude)) = (number(&latitude), number(&longitude)) else {
            return false;
        };
        (-90.0..=90.0).contains(&latitude) && (-180.0..=180.0).contains(&longitude)
    }
}

impl ValidationRule for ValidCoordinates {
    // The trait's method is async; the check needs no await.
    #[allow(clippy::unused_async_trait_impl)]
    async fn validate(&self, field: &Field<'_>) -> Result<(), RuleError> {
        if Self::passes(field.value) {
            Ok(())
        } else {
            Err(field.reject(translation::trans(&format!(
                "{}::validation.coordinates",
                crate::NAMESPACE
            ))))
        }
    }
}

/// One half of the pair, as PHP holds it.
enum Half<'a> {
    Text(String),
    Value(&'a InputValue),
}

fn extract(value: Option<&InputValue>) -> (Option<Half<'_>>, Option<Half<'_>>) {
    match value {
        Some(InputValue::String(text)) if text.contains(',') => {
            let (latitude, longitude) = text.split_once(',').unwrap_or_default();
            (
                Some(Half::Text(php::trim(latitude).to_owned())),
                Some(Half::Text(php::trim(longitude).to_owned())),
            )
        }
        Some(InputValue::Object(_)) => {
            let first = |keys: &[&str]| {
                keys.iter()
                    .find_map(|key| value.and_then(|value| value.get(key)).filter(|found| !found.is_null()))
                    .map(Half::Value)
            };
            (
                first(&["latitude", "lat", "0"]),
                first(&["longitude", "lng", "lon", "1"]),
            )
        }
        Some(InputValue::Array(items)) => {
            let at = |index: usize| items.get(index).filter(|found| !found.is_null()).map(Half::Value);
            (at(0), at(1))
        }
        _ => (None, None),
    }
}

/// `is_numeric($half) ? (float) $half : null`.
fn number(half: &Half<'_>) -> Option<f64> {
    let text = match half {
        Half::Text(text) | Half::Value(InputValue::String(text)) => text.as_str(),
        Half::Value(InputValue::Number(number)) => return number.as_f64(),
        Half::Value(_) => return None,
    };
    php::is_numeric_str(text).then(|| php::float_cast_str(text))
}
