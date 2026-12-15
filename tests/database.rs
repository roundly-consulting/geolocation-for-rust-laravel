//! The local MaxMind database: the provider, the update action and its command.

mod common;

use std::path::PathBuf;

use geolocation_for_rust_laravel::{DatabaseUpdate, GeolocationError, GeolocationFake, geolocation};
use laravel::http::client::{self, Request};
use laravel::testing::prelude::*;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/GeoIP2-City-Test.mmdb");

fn tar_entry(name: &str, data: &[u8]) -> Vec<u8> {
    let mut header = vec![0_u8; 512];
    header[..name.len()].copy_from_slice(name.as_bytes());
    header[100..107].copy_from_slice(b"0000644");
    header[124..135].copy_from_slice(format!("{:011o}", data.len()).as_bytes());
    header[156] = b'0';
    header[257..263].copy_from_slice(b"ustar\0");
    header[148..156].copy_from_slice(b"        ");
    let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
    header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
    let mut entry = header;
    entry.extend_from_slice(data);
    entry.resize(512 + data.len().div_ceil(512) * 512, 0);
    entry
}

fn gzip(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
    out.extend(miniz_oxide::deflate::compress_to_vec(data, 6));
    out.extend(crc::Crc::<u32>::new(&crc::CRC_32_ISO_HDLC).checksum(data).to_le_bytes());
    out.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
    out
}

fn archive(members: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar: Vec<u8> = members.iter().flat_map(|(name, data)| tar_entry(name, data)).collect();
    tar.extend(vec![0_u8; 1024]);
    gzip(&tar)
}

fn scratch() -> PathBuf {
    std::env::temp_dir().join(format!("geolocation-test-{}", laravel::str::random(12)))
}

fn licensed() -> Application {
    common::create_with(&[("MAXMIND_LICENSE_KEY", "abc123")])
}

#[laravel::test(app = licensed)]
async fn the_update_downloads_unpacks_and_installs_the_edition(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let database = std::fs::read(FIXTURE)?;
    let http = client::fake().with(
        "*",
        client::response().body(archive(&[
            ("GeoLite2-City_20240101/README.txt", b"read me"),
            ("GeoLite2-City_20240101/GeoLite2-City.mmdb", &database),
        ])),
    );
    let directory = scratch();
    let path = directory.join("nested/City.mmdb").to_string_lossy().into_owned();
    let written = geolocation()
        .await?
        .update_database(DatabaseUpdate::new().path(path.clone()))
        .await?;
    assert_eq!(written, path);
    assert_eq!(std::fs::read(&path)?, database);
    http.assert_sent(|request: &Request| {
        request.url()
            == "https://download.maxmind.com/app/geoip_download?edition_id=GeoLite2-City&license_key=abc123&suffix=tar.gz"
    });
    // No temporary file is left next to the database.
    assert_eq!(std::fs::read_dir(directory.join("nested"))?.count(), 1);
    std::fs::remove_dir_all(directory)?;
    Ok(())
}

#[laravel::test(app = licensed)]
async fn the_update_falls_back_to_any_mmdb_member(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let _http = client::fake().with("*", client::response().body(archive(&[("x/Other.mmdb", b"db")])));
    let directory = scratch();
    let path = directory.join("City.mmdb").to_string_lossy().into_owned();
    geolocation()
        .await?
        .update_database(DatabaseUpdate::new().edition("GeoIP2-City").path(path.clone()))
        .await?;
    assert_eq!(std::fs::read(&path)?, b"db");
    std::fs::remove_dir_all(directory)?;
    Ok(())
}

#[laravel::test(app = licensed)]
async fn update_failures_say_why_without_the_key(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let api = geolocation().await?;
    let directory = scratch();
    let path = directory.join("City.mmdb").to_string_lossy().into_owned();
    let update = || DatabaseUpdate::new().path(path.clone());

    let http = client::fake().with("*", 401);
    let error = api.update_database(update()).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "Download failed: HTTP 401 for https://download.maxmind.com/app/geoip_download?edition_id=GeoLite2-City&license_key=[redacted]&suffix=tar.gz"
    );
    assert!(error.is_update_failure());
    drop(http);

    let _http = client::fake().with("*", client::response().body("not gzip"));
    let error = api.update_database(update()).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "Could not unpack the database: The downloaded archive is not valid gzip data."
    );

    let _http = client::fake().with("*", client::response().body(archive(&[("README", b"x")])));
    let error = api.update_database(update()).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "Could not unpack the database: No .mmdb file was found inside the [GeoLite2-City] archive."
    );

    let _http = client::fake().with("*", client::failed_connection());
    let error = api.update_database(update()).await.unwrap_err();
    assert!(matches!(error, GeolocationError::DownloadFailed { .. }), "{error}");
    assert!(!error.to_string().contains("abc123"), "{error}");
    // A failed update leaves nothing behind.
    if directory.exists() {
        assert_eq!(std::fs::read_dir(&directory)?.count(), 0);
        std::fs::remove_dir_all(directory)?;
    }
    Ok(())
}

#[laravel::test(app = common::create)]
async fn the_update_needs_a_license_key(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let error = geolocation()
        .await?
        .update_database(DatabaseUpdate::new())
        .await
        .unwrap_err();
    assert!(matches!(error, GeolocationError::MissingLicenseKey));
    Ok(())
}

#[laravel::test(app = licensed)]
async fn the_update_command_reports_success_and_failure(app: Application) -> laravel::Result<()> {
    let database = std::fs::read(FIXTURE)?;
    let directory = scratch();
    let path = directory.join("City.mmdb").to_string_lossy().into_owned();
    let http = client::fake().with(
        "*",
        client::sequence()
            .push(client::response().body(archive(&[("d/GeoLite2-Country.mmdb", &database)])))
            .push(401),
    );
    app.command(&format!(
        "geolocation:db:update --edition=GeoLite2-Country --path={path}"
    ))
    .await
    .assert_successful()
    .assert_error_output_contains("Downloading the MaxMind database...")
    .assert_error_output_contains(&format!("MaxMind database written to [{path}]."));
    http.assert_sent(|request: &Request| request.url().contains("edition_id=GeoLite2-Country"));
    app.command(&format!("geolocation:db:update --path={path}"))
        .await
        .assert_exit_code(1)
        .assert_error_output_contains("license_key=[redacted]");
    std::fs::remove_dir_all(directory)?;

    let fake = GeolocationFake::install(&app).await;
    app.command("geolocation:db:update").await.assert_successful();
    fake.assert_database_updated(Some("GeoLite2-City"));
    Ok(())
}

fn local() -> Application {
    common::create_with(&[
        ("MAXMIND_DB_ENABLED", "true"),
        ("MAXMIND_DB_PATH", FIXTURE),
        ("GEOLOCATION_PIPELINE", "maxmind_database"),
    ])
}

#[laravel::test(app = local)]
async fn the_local_database_answers_without_a_request(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let http = client::fake();
    let api = geolocation().await?;
    let location = api.locate_ip("81.2.69.142").await?.unwrap();
    assert_eq!(
        (
            location.city.as_str(),
            location.country_iso_code.as_str(),
            location.timezone.as_str()
        ),
        ("London", "GB", "Europe/London")
    );
    assert_eq!(location.human_readable, "London, England, GB");
    assert_eq!(api.locate_ip("10.10.10.10").await?, None);
    assert_eq!(api.locate_address("London").await?, None);
    http.assert_nothing_sent();
    Ok(())
}

fn missing() -> Application {
    common::create_with(&[
        ("MAXMIND_DB_ENABLED", "true"),
        ("MAXMIND_DB_PATH", "/nonexistent/GeoLite2-City.mmdb"),
        ("GEOLOCATION_PIPELINE", "maxmind_database"),
    ])
}

#[laravel::test(app = missing)]
async fn a_missing_database_says_how_to_get_one(app: Application) -> laravel::Result<()> {
    let _ = &app;
    let error = geolocation().await?.locate_ip("81.2.69.142").await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "The MaxMind database at [/nonexistent/GeoLite2-City.mmdb] does not exist. Download it by configuring a MaxMind account ID and license key, then running: laravel geolocation:db:update"
    );
    Ok(())
}
