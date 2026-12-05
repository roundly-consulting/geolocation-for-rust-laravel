//! Google: the Geocoding API (addresses and coordinates) and the Routes API (distances and
//! distance matrices).

use std::collections::BTreeMap;
use std::sync::LazyLock;
use std::time::Duration;

use laravel::http::client;
use package_toolkit_for_rust_laravel::async_trait;
use regex::Regex;
use serde_json::{Value, json};

use super::http::{Reply, Transport, join, query as build_query, with_query};
use super::{GeolocationProvider, timeout, token};
use crate::config::GoogleConfig;
use crate::php::{self, JsonFlags};
use crate::{
    Coordinates, Distance, DistanceMatrix, DistanceQuery, DistanceType, GeolocationError, GeolocationQuery,
    GeolocationType, Location, ProviderContext,
};

const ROUTE_MATRIX_FIELDS: &str =
    "originIndex,destinationIndex,status,condition,distanceMeters,duration,localizedValues";

/// The Routes API's element limit per request.
const ROUTE_MATRIX_MAX_ELEMENTS: usize = 625;

/// PHP's `/^(\d+(?:\.\d+)?)s$/`: ASCII digits, and `$` also matches before a final newline.
static DURATION: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\A([0-9]+(?:\.[0-9]+)?)s\n?\z").ok());

/// The PHP twin's `GoogleProvider`.
pub(crate) struct Google;

/// One tile's cells: `cells[origin][destination]`, as the API numbered them.
type Cells = BTreeMap<i64, BTreeMap<i64, Option<Distance>>>;

struct Settings {
    config: GoogleConfig,
    key: Option<String>,
    timeout: Duration,
}

impl Settings {
    fn new(context: &ProviderContext) -> Self {
        let config = GoogleConfig::current();
        let key = token(context, config.key.as_ref());
        Self {
            config,
            key,
            timeout: timeout(context),
        }
    }

    fn transport<'a>(&self, context: &'a ProviderContext) -> Transport<'a> {
        Transport {
            provider: context.name(),
            attempts: self.config.retry,
            delay: Duration::from_millis(self.config.retry_delay),
            timeout: self.timeout,
            rate_limits: self.config.rate_limits(),
            secrets: self.key.iter().cloned().collect(),
        }
    }

    fn secrets(&self) -> [Option<&str>; 1] {
        [self.key.as_deref()]
    }
}

#[async_trait]
impl GeolocationProvider for Google {
    async fn locate(
        &self,
        query: &GeolocationQuery,
        context: &ProviderContext,
    ) -> Result<Option<Location>, GeolocationError> {
        let parameter = match (query.latitude, query.longitude, query.address.as_deref()) {
            (Some(latitude), Some(longitude), _) => (
                "latlng",
                format!("{},{}", php::decimal(latitude), php::decimal(longitude)),
            ),
            (_, _, Some(address)) if !address.is_empty() => ("address", address.to_owned()),
            _ => return Ok(None),
        };
        let settings = Settings::new(context);
        let url = with_query(
            join(&settings.config.url, "/geocode/json"),
            &build_query(&[("key", settings.key.as_deref()), (parameter.0, Some(&parameter.1))]),
        );
        let reply = settings
            .transport(context)
            .send(|| client::get(url.clone()).accept_json())
            .await?;
        if reply.failed() {
            return Ok(None);
        }
        if let Some(Value::String(status)) = reply.json_at("status")
            && status != "OK"
            && status != "ZERO_RESULTS"
        {
            let reason = match reply.json_at("error_message") {
                Some(Value::String(message)) if !message.is_empty() => format!("{status}: {message}"),
                _ => status.clone(),
            };
            return Err(GeolocationError::rejected(context.name(), &reason, &settings.secrets()));
        }
        let Some(result) = reply.json_at("results.0").filter(|result| php::is_array(result)) else {
            return Ok(None);
        };
        to_location(result)
            .map(Some)
            .map_err(|reason| GeolocationError::malformed(context.name(), reason))
    }

    async fn distance(
        &self,
        query: &DistanceQuery,
        context: &ProviderContext,
    ) -> Result<Option<Distance>, GeolocationError> {
        let settings = Settings::new(context);
        let cells = route_matrix(&settings, context, &[query.from()?], &[query.to()?], query.kind).await?;
        Ok(cells.get(&0).and_then(|row| row.get(&0)).cloned().flatten())
    }

    async fn distance_matrix(
        &self,
        origins: &[Coordinates],
        destinations: &[Coordinates],
        kind: DistanceType,
        context: &ProviderContext,
    ) -> Result<Option<DistanceMatrix>, GeolocationError> {
        let mut matrix = DistanceMatrix {
            origins: origins.to_vec(),
            destinations: destinations.to_vec(),
            rows: Vec::new(),
        };
        if origins.is_empty() || destinations.is_empty() {
            return Ok(Some(matrix));
        }
        let settings = Settings::new(context);
        let (rows_per_tile, columns_per_tile) = tile_size(origins.len(), destinations.len());
        matrix.rows = vec![vec![None; destinations.len()]; origins.len()];
        for (tile_row, origin_tile) in origins.chunks(rows_per_tile).enumerate() {
            for (tile_column, destination_tile) in destinations.chunks(columns_per_tile).enumerate() {
                let cells = match route_matrix(&settings, context, origin_tile, destination_tile, kind).await {
                    Ok(cells) => cells,
                    // An unreachable or refusing API leaves the tile's cells empty rather than
                    // failing the whole grid.
                    Err(error) if error.is_unavailable() => continue,
                    Err(error) => return Err(error),
                };
                for (origin, row) in cells {
                    for (destination, distance) in row {
                        // The API numbers elements within the request: an index outside the
                        // tile is junk and must not land in a neighbouring tile's cell.
                        let (Ok(origin), Ok(destination)) = (usize::try_from(origin), usize::try_from(destination))
                        else {
                            continue;
                        };
                        if origin < origin_tile.len() && destination < destination_tile.len() {
                            matrix.rows[tile_row * rows_per_tile + origin]
                                [tile_column * columns_per_tile + destination] = distance;
                        }
                    }
                }
            }
        }
        Ok(Some(matrix))
    }
}

/// The tile shape that needs the fewest requests within the element limit: `(rows, columns)`.
pub(crate) fn tile_size(origins: usize, destinations: usize) -> (usize, usize) {
    let mut best = (1, 1);
    let mut fewest = usize::MAX;
    for rows in 1..=origins.min(ROUTE_MATRIX_MAX_ELEMENTS) {
        let columns = destinations.min(ROUTE_MATRIX_MAX_ELEMENTS / rows).max(1);
        let requests = origins.div_ceil(rows) * destinations.div_ceil(columns);
        if requests < fewest {
            best = (rows, columns);
            fewest = requests;
        }
    }
    best
}

async fn route_matrix(
    settings: &Settings,
    context: &ProviderContext,
    origins: &[Coordinates],
    destinations: &[Coordinates],
    kind: DistanceType,
) -> Result<Cells, GeolocationError> {
    let body = php::json_encode(&route_matrix_body(origins, destinations, kind), JsonFlags::default());
    let url = join(&settings.config.routes_url, "/distanceMatrix/v2:computeRouteMatrix");
    let reply = settings
        .transport(context)
        .send(|| {
            // Never redirected: the client would forward the custom key header to another host.
            let request = client::post(url.clone())
                .configure_transport(|transport| transport.redirect(client::reqwest::redirect::Policy::none()))
                .accept_json()
                .header("X-Goog-FieldMask", ROUTE_MATRIX_FIELDS);
            let request = match &settings.key {
                Some(key) => request.header("X-Goog-Api-Key", key),
                None => request,
            };
            request.body(body.clone(), "application/json")
        })
        .await?;
    if reply.failed() || reply.redirect() || error_object(&reply).is_some() {
        return Err(rejected(settings, context, &reply));
    }
    let elements: Vec<&Value> = match &reply.json {
        None => Vec::new(),
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(map)) => map.values().collect(),
        Some(scalar) => vec![scalar],
    };
    let mut cells = Cells::new();
    for element in elements.into_iter().filter(|element| php::is_array(element)) {
        // Proto3 JSON may leave a zero index out.
        let index = |key: &str| php::key(element, key).map_or(Some(0), Value::as_i64);
        if let (Some(origin), Some(destination)) = (index("originIndex"), index("destinationIndex")) {
            let distance = element_to_distance(element, kind)
                .map_err(|reason| GeolocationError::malformed(context.name(), reason))?;
            cells.entry(origin).or_default().insert(destination, distance);
        }
    }
    Ok(cells)
}

/// `$response->json('error')`, else `$response->json('0.error')`, when it is an array.
fn error_object(reply: &Reply) -> Option<&Value> {
    reply
        .json_at("error")
        .filter(|error| php::is_array(error))
        .or_else(|| reply.json_at("0.error").filter(|error| php::is_array(error)))
}

fn rejected(settings: &Settings, context: &ProviderContext, reply: &Reply) -> GeolocationError {
    let error = reply.json_at("error").or_else(|| reply.json_at("0.error"));
    let text = |key: &str| match error
        .filter(|error| php::is_array(error))
        .and_then(|error| php::key(error, key))
    {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    let status = text("status").unwrap_or_else(|| format!("HTTP {}", reply.status));
    let reason = match text("message") {
        Some(message) => format!("{status}: {message}"),
        None => status,
    };
    GeolocationError::rejected(context.name(), &reason, &settings.secrets())
}

fn route_matrix_body(origins: &[Coordinates], destinations: &[Coordinates], kind: DistanceType) -> Value {
    let waypoint = |point: &Coordinates| {
        json!({"waypoint": {"location": {"latLng": {
            "latitude": php::float_value(point.latitude()),
            "longitude": php::float_value(point.longitude()),
        }}}})
    };
    let mut body = json!({
        "origins": origins.iter().map(waypoint).collect::<Vec<_>>(),
        "destinations": destinations.iter().map(waypoint).collect::<Vec<_>>(),
        "travelMode": if kind == DistanceType::Driving { "DRIVE" } else { "WALK" },
    });
    // Traffic-unaware, like the Distance Matrix default it replaces: it keeps the request in the
    // Essentials SKU. A routing preference is only valid for DRIVE.
    if kind == DistanceType::Driving
        && let Value::Object(map) = &mut body
    {
        map.insert(
            "routingPreference".to_owned(),
            Value::String("TRAFFIC_UNAWARE".to_owned()),
        );
    }
    body
}

/// One matrix element as a distance; `None` when there is no route. `Err` where PHP can't cast
/// a number (a duration or a length no integer holds).
fn element_to_distance(element: &Value, kind: DistanceType) -> Result<Option<Distance>, String> {
    let status_failed = php::key(element, "status")
        .filter(|status| php::is_array(status))
        .is_some_and(|status| php::key(status, "code").is_some_and(|code| code.as_i64() != Some(0)));
    let route_exists =
        matches!(php::key(element, "condition"), Some(Value::String(condition)) if condition == "ROUTE_EXISTS");
    if status_failed || !route_exists {
        return Ok(None);
    }
    let duration = match php::key(element, "duration") {
        None => "0s",
        Some(Value::String(duration)) => duration.as_str(),
        Some(_) => return Ok(None),
    };
    let Some(captures) = DURATION.as_ref().and_then(|pattern| pattern.captures(duration)) else {
        return Ok(None);
    };
    let seconds = php::round(php::float_cast_str(&captures[1]));
    let seconds = php::int_cast_float(seconds).ok_or_else(|| format!("duration [{duration}] is out of range"))?;
    let meters = match php::key(element, "distanceMeters").filter(|meters| php::is_numeric(meters)) {
        None => 0,
        Some(Value::String(text)) => php::int_cast_str(text),
        Some(number) => match number.as_i64() {
            Some(integer) => integer,
            None => php::int_cast_float(php::float_cast(number)).ok_or("distanceMeters is out of range")?,
        },
    };
    let localized = php::key(element, "localizedValues").filter(|localized| php::is_array(localized));
    let text = |field: &str| match localized
        .and_then(|localized| php::key(localized, field))
        .filter(|value| php::is_array(value))
        .and_then(|value| php::key(value, "text"))
    {
        Some(Value::String(text)) if !text.is_empty() => Some(text.clone()),
        _ => None,
    };
    Ok(Some(Distance {
        human_readable_distance: text("distance").unwrap_or_else(|| format!("{meters} m")),
        distance_in_meters: meters,
        human_readable_duration: text("duration").unwrap_or_else(|| format!("{seconds} s")),
        duration_in_seconds: seconds,
        kind,
    }))
}

/// A geocoding result as a location. `Err` where PHP fails: no `geometry.location.lat`/`lng`,
/// or an array where a string belongs.
fn to_location(result: &Value) -> Result<Location, String> {
    let components: Vec<&Value> = match php::key(result, "address_components") {
        None => Vec::new(),
        Some(Value::Array(items)) => items.iter().collect(),
        Some(Value::Object(map)) => map.values().collect(),
        Some(_) => return Err("[address_components] is not an array".to_owned()),
    };
    let location = required(result, "geometry")
        .and_then(|geometry| required(geometry, "location"))
        .ok_or("the result has no [geometry.location]")?;
    let latitude = required_value(location, "lat").ok_or("the result has no [geometry.location.lat]")?;
    let longitude = required_value(location, "lng").ok_or("the result has no [geometry.location.lng]")?;
    let human_readable = match php::key(result, "formatted_address") {
        None => String::new(),
        Some(value) => php::string_cast(value).ok_or("[formatted_address] is not a string")?,
    };
    let component = |kind: &str, key: &str| component(&components, kind, key);
    let street = match component("street_address", "long_name")? {
        Some(street) => street,
        None => component("route", "long_name")?.unwrap_or_default(),
    };
    Ok(Location::new(
        human_readable,
        street,
        component("locality", "long_name")?.unwrap_or_default(),
        component("country", "short_name")?.unwrap_or_default(),
        php::float_cast(latitude),
        php::float_cast(longitude),
        GeolocationType::Geolocation,
    )
    .region(component("administrative_area_level_1", "long_name")?.unwrap_or_default())
    .postal_code(component("postal_code", "long_name")?.unwrap_or_default()))
}

/// `$array[$key]` where PHP warns when the key is missing: the array must hold the key (its
/// value may be `null`, which is then not an array to read further from).
fn required_value<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    match value {
        Value::Object(map) => map.get(key),
        Value::Array(items) => key.parse::<usize>().ok().and_then(|index| items.get(index)),
        _ => None,
    }
}

/// [`required_value`] that must itself be an array to read further from.
fn required<'a>(value: &'a Value, key: &str) -> Option<&'a Value> {
    required_value(value, key).filter(|found| php::is_array(found))
}

/// The first component whose `types` hold `kind`: its `key`, cast to a string.
fn component(components: &[&Value], kind: &str, key: &str) -> Result<Option<String>, String> {
    for component in components {
        let types = match php::key(component, "types").filter(|_| php::is_array(component)) {
            None => continue,
            Some(Value::Array(types)) => types.iter().collect::<Vec<_>>(),
            Some(Value::Object(types)) => types.values().collect(),
            Some(_) => return Err("a component's [types] is not an array".to_owned()),
        };
        if types.iter().any(|candidate| candidate.as_str() == Some(kind)) {
            return match php::key(component, key) {
                None => Ok(None),
                Some(value) => php::string_cast(value)
                    .map(Some)
                    .ok_or_else(|| format!("a component's [{key}] is not a string")),
            };
        }
    }
    Ok(None)
}
