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
    let Some(input) = value else {
        return (None, None);
    };
    if let Some(text) = input.as_str() {
        let Some((latitude, longitude)) = text.split_once(',') else {
            return (None, None);
        };
        return (
            Some(Half::Text(php::trim(latitude).to_owned())),
            Some(Half::Text(php::trim(longitude).to_owned())),
        );
    }
    if input.is_object() {
        let first = |keys: &[&str]| {
            keys.iter()
                .find_map(|key| input.get(key).filter(|found| !found.is_null()))
                .map(Half::Value)
        };
        return (
            first(&["latitude", "lat", "0"]),
            first(&["longitude", "lng", "lon", "1"]),
        );
    }
    if let Some(items) = input.as_array() {
        let at = |index: usize| items.get(index).filter(|found| !found.is_null()).map(Half::Value);
        return (at(0), at(1));
    }
    (None, None)
}

/// `is_numeric($half) ? (float) $half : null`.
fn number(half: &Half<'_>) -> Option<f64> {
    let text = match half {
        Half::Text(text) => text.as_str(),
        Half::Value(value) => {
            if let Some(number) = value.as_number() {
                return number.as_f64();
            }
            value.as_str()?
        }
    };
    php::is_numeric_str(text).then(|| php::float_cast_str(text))
}
