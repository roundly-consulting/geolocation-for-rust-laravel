//! `HasLocation` on a host model: its coordinates and the radius filter, on SQLite (and on
//! PostgreSQL in CI's pgsql leg).

mod common;

use geolocation_for_rust_laravel::{Coordinates, GeolocationError, HasLocation, within_radius};
use laravel::model::{create, model};
use laravel::testing::prelude::*;

laravel::db::migrations!(fn fixture_migrations = "tests/migrations");

/// A host model with a position.
#[model]
pub struct Branch {
    /// The key.
    pub id: i64,
    /// The name.
    pub name: String,
    /// The latitude.
    pub latitude: Option<f64>,
    /// The longitude.
    pub longitude: Option<f64>,
}

impl HasLocation for Branch {
    fn latitude(&self) -> Option<f64> {
        self.latitude
    }

    fn longitude(&self) -> Option<f64> {
        self.longitude
    }
}

fn app() -> Application {
    common::configure()
        .with_envs([
            (
                "DB_CONNECTION",
                std::env::var("DB_CONNECTION").unwrap_or_else(|_| "sqlite".to_owned()),
            ),
            (
                "DATABASE_URL",
                std::env::var("DATABASE_URL").unwrap_or_else(|_| "sqlite::memory:".to_owned()),
            ),
        ])
        .with_migrations(fixture_migrations())
        .refresh_database()
        .create()
}

async fn branch(name: &str, latitude: Option<f64>, longitude: Option<f64>) -> laravel::Result<Branch> {
    create!(Branch {
        name,
        latitude,
        longitude
    })
    .await
}

async fn names(condition: laravel::db::Condition) -> laravel::Result<Vec<String>> {
    let mut names: Vec<String> = Branch::query()
        .filter(condition)
        .get()
        .await?
        .into_iter()
        .map(|branch| branch.name)
        .collect();
    names.sort();
    Ok(names)
}

#[laravel::test(app = app)]
async fn the_radius_filter_keeps_rows_inside_the_box(app: Application) -> laravel::Result<()> {
    let _ = &app;
    branch("bratislava", Some(48.1486), Some(17.1077)).await?;
    branch("vienna", Some(48.2082), Some(16.3738)).await?;
    branch("prague", Some(50.0755), Some(14.4378)).await?;
    branch("nowhere", None, None).await?;
    let center = Coordinates::new(48.1486, 17.1077)?;
    assert_eq!(names(Branch::within_radius(&center, 10.0)?).await?, ["bratislava"]);
    assert_eq!(
        names(Branch::within_radius(&center, 100.0)?).await?,
        ["bratislava", "vienna"]
    );
    assert_eq!(
        names(Branch::within_radius(&center, 400.0)?).await?,
        ["bratislava", "prague", "vienna"]
    );
    Ok(())
}

#[laravel::test(app = app)]
async fn the_radius_filter_wraps_across_the_antimeridian(app: Application) -> laravel::Result<()> {
    let _ = &app;
    branch("east", Some(0.0), Some(179.9)).await?;
    branch("west", Some(0.0), Some(-179.9)).await?;
    branch("greenwich", Some(0.0), Some(0.0)).await?;
    let center = Coordinates::new(0.0, 180.0)?;
    assert_eq!(
        names(within_radius("latitude", "longitude", &center, 50.0)?).await?,
        ["east", "west"]
    );
    // Near a pole the box spans every longitude.
    branch("pole", Some(89.9), Some(-120.0)).await?;
    let north = Coordinates::new(90.0, 0.0)?;
    assert_eq!(names(Branch::within_radius(&north, 50.0)?).await?, ["pole"]);
    Ok(())
}

#[laravel::test(app = app)]
async fn a_model_reads_its_coordinates(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let located = branch("bratislava", Some(48.1486), Some(17.1077)).await?;
    assert_eq!(located.coordinates()?, Some(Coordinates::new(48.1486, 17.1077)?));
    let half = branch("half", Some(1.0), None).await?;
    assert_eq!(half.coordinates()?, None);
    let broken = branch("broken", Some(91.0), Some(0.0)).await?;
    assert!(matches!(
        broken.coordinates(),
        Err(GeolocationError::InvalidLatitude { .. })
    ));
    let error = Branch::within_radius(&Coordinates::new(0.0, 0.0)?, f64::NAN).unwrap_err();
    assert_eq!(error.to_string(), "Radius [NAN] is not a number.");
    Ok(())
}
