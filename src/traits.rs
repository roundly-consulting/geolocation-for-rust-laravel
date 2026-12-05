//! Traits for host types: models with a position, and the request's location.

use laravel::db::{self, Condition, col};
use laravel::http::Request;
use package_toolkit_for_rust_laravel::async_trait;

use crate::{Coordinates, GeolocationError, Location};

/// A model with latitude and longitude columns (the PHP twin's `HasLocation` trait and
/// `CoordinatesCast`): its coordinates, and a radius filter for its queries.
///
/// ```ignore
/// #[model]
/// pub struct Branch {
///     pub id: u64,
///     pub latitude: Option<f64>,
///     pub longitude: Option<f64>,
/// }
///
/// impl HasLocation for Branch {
///     fn latitude(&self) -> Option<f64> { self.latitude }
///     fn longitude(&self) -> Option<f64> { self.longitude }
/// }
///
/// let nearby = Branch::query().filter(Branch::within_radius(&center, 25.0)?).get().await?;
/// ```
pub trait HasLocation {
    /// The latitude column.
    const LATITUDE_COLUMN: &'static str = "latitude";
    /// The longitude column.
    const LONGITUDE_COLUMN: &'static str = "longitude";

    /// The stored latitude.
    fn latitude(&self) -> Option<f64>;

    /// The stored longitude.
    fn longitude(&self) -> Option<f64>;

    /// The coordinates, `None` when either column is empty.
    ///
    /// # Errors
    ///
    /// When a stored value is out of range.
    fn coordinates(&self) -> Result<Option<Coordinates>, GeolocationError> {
        match (self.latitude(), self.longitude()) {
            (Some(latitude), Some(longitude)) => Coordinates::new(latitude, longitude).map(Some),
            _ => Ok(None),
        }
    }

    /// Rows within the bounding box of the circle of `radius_km` around `center` (a cheap,
    /// index-friendly prefilter; refine with [`Coordinates::distance_to`] for an exact circle).
    ///
    /// # Errors
    ///
    /// [`GeolocationError::InvalidRadius`] when the radius is not a number.
    fn within_radius(center: &Coordinates, radius_km: f64) -> Result<Condition, GeolocationError>
    where
        Self: Sized,
    {
        within_radius(Self::LATITUDE_COLUMN, Self::LONGITUDE_COLUMN, center, radius_km)
    }
}

/// The PHP twin's `scopeWithinRadius` on any two columns: the latitude between the box's
/// bounds, and the longitude between them, or (when the box crosses the antimeridian) east of
/// its west edge or west of its east edge. Every bound is a typed `f64` parameter.
///
/// # Errors
///
/// [`GeolocationError::InvalidRadius`] when the radius is not a number.
pub fn within_radius(
    latitude_column: &str,
    longitude_column: &str,
    center: &Coordinates,
    radius_km: f64,
) -> Result<Condition, GeolocationError> {
    let bounds = center.bounding_box(radius_km)?;
    let (south_west, north_east) = (bounds.south_west, bounds.north_east);
    let latitude = col(latitude_column).between(south_west.latitude(), north_east.latitude());
    let longitude = if bounds.crosses_antimeridian() {
        db::any([
            col(longitude_column).ge(south_west.longitude()),
            col(longitude_column).le(north_east.longitude()),
        ])
    } else {
        col(longitude_column).between(south_west.longitude(), north_east.longitude())
    };
    Ok(db::all([latitude, longitude]))
}

/// The location of the client that sent a request (the PHP twin's `$request->location()`).
#[async_trait]
pub trait RequestLocation {
    /// The client IP's location, `None` when the IP is unknown or no provider knows it.
    ///
    /// # Errors
    ///
    /// As [`GeolocationApi::locate_ip`](crate::GeolocationApi::locate_ip).
    async fn location(&self) -> Result<Option<Location>, GeolocationError>;
}

#[async_trait]
impl RequestLocation for Request {
    async fn location(&self) -> Result<Option<Location>, GeolocationError> {
        let ip = self.ip();
        // A request built by hand has no peer: there is no IP to locate.
        if ip.is_unspecified() {
            return Ok(None);
        }
        let api = crate::geolocation().await.map_err(GeolocationError::framework)?;
        api.locate_ip(&ip.to_string()).await
    }
}
