//! The `geolocation:*` console commands, with the PHP twin's names, arguments, options and
//! output.

use laravel::console::{Console, command};

use crate::php;
use crate::{DatabaseUpdate, GeolocationQuery};

/// Resolve a location for an IP address or street address.
#[command("geolocation:locate")]
pub async fn locate(
    /// An IP address, or with --address a street address.
    target: String,
    /// Treat the target as a street address.
    #[arg(long)]
    address: bool,
    /// Output the resolved location as JSON.
    #[arg(long)]
    json: bool,
    console: &mut Console,
) -> laravel::Result<u8> {
    let query = if address {
        GeolocationQuery::for_address(target.as_str())
    } else {
        GeolocationQuery::for_ip(target.as_str())
    };
    let Some(location) = crate::geolocation().await?.locate(query).await? else {
        console.error(format!("Could not resolve a location for [{target}]."));
        return Ok(1);
    };
    if json {
        console.line(location.to_json_pretty());
        return Ok(0);
    }
    let rows: Vec<[String; 2]> = [
        ("humanReadable", location.human_readable.clone()),
        ("street", location.street.clone()),
        ("city", location.city.clone()),
        ("region", location.region.clone()),
        ("postalCode", location.postal_code.clone()),
        ("countryIsoCode", location.country_iso_code.clone()),
        ("latitude", php::float_to_string(location.latitude)),
        ("longitude", php::float_to_string(location.longitude)),
        ("timezone", location.timezone.clone()),
        ("type", location.kind.as_str().to_owned()),
    ]
    .into_iter()
    .map(|(field, value)| [field.to_owned(), value])
    .collect();
    console.table(["Field", "Value"], rows);
    Ok(0)
}

/// Download or refresh the MaxMind GeoLite2/GeoIP2 database file.
#[command("geolocation:db:update")]
pub async fn update_database(
    /// The MaxMind edition id to download (defaults to config).
    #[arg(long)]
    edition: Option<String>,
    /// Where to write the .mmdb file (defaults to config).
    #[arg(long)]
    path: Option<String>,
    console: &mut Console,
) -> laravel::Result<u8> {
    console.info("Downloading the MaxMind database...");
    let update = DatabaseUpdate {
        edition: edition.filter(|edition| !edition.is_empty()),
        path: path.filter(|path| !path.is_empty()),
    };
    match crate::geolocation().await?.update_database(update).await {
        Ok(destination) => {
            console.info(format!("MaxMind database written to [{destination}]."));
            Ok(0)
        }
        Err(error) if error.is_update_failure() => {
            console.error(error.to_string());
            Ok(1)
        }
        Err(error) => Err(error.into()),
    }
}
