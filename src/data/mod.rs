//! The value types the API takes and returns (the PHP twin's DTOs).

pub(crate) mod coordinates;
mod distance;
mod location;
mod query;
mod scope;

pub use coordinates::{BoundingBox, Coordinates};
pub use distance::{Distance, DistanceMatrix};
pub use location::Location;
pub use query::{CachedQuery, DatabaseUpdate, DistanceMatrixQuery, DistanceQuery, GeolocationQuery};
pub use scope::{ProviderContext, ProviderSettings, Scope};
