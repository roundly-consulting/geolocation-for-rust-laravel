use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use laravel::context::Context;
use laravel::http::client;

use crate::archive;
use crate::config::MaxMindDatabaseConfig;
use crate::providers::http::{query, with_query};
use crate::redactor::redact;
use crate::{DatabaseUpdate, GeolocationConfig, GeolocationError};

/// The largest download accepted (GeoIP2 City is about 70 MB compressed).
const MAX_DOWNLOAD_BYTES: usize = 512 * 1024 * 1024;

/// Downloads a MaxMind database edition with the configured license key, unpacks its `.mmdb`
/// and moves it into place atomically (a temporary file next to the destination, then a
/// rename), so a reader never sees half a file.
#[derive(Debug, Clone, Default)]
pub struct UpdateDatabase;

impl UpdateDatabase {
    /// The path the database was written to.
    ///
    /// # Errors
    ///
    /// [`GeolocationError::MissingLicenseKey`], [`GeolocationError::MissingDestination`],
    /// [`GeolocationError::DownloadFailed`] (the license key redacted) or
    /// [`GeolocationError::UnpackFailed`].
    pub async fn execute(&self, input: DatabaseUpdate) -> Result<String, GeolocationError> {
        let config = MaxMindDatabaseConfig::current();
        let license_key = config
            .license_key
            .as_ref()
            .map(|key| key.expose().to_owned())
            .filter(|key| !key.is_empty())
            .ok_or(GeolocationError::MissingLicenseKey)?;
        let edition = input
            .edition
            .filter(|edition| !edition.is_empty())
            .or_else(|| Some(config.edition.clone()).filter(|edition| !edition.trim().is_empty()))
            .unwrap_or_else(|| "GeoLite2-City".to_owned());
        let destination = input
            .path
            .filter(|path| !path.is_empty())
            .unwrap_or_else(|| config.database_path());
        if destination.is_empty() {
            return Err(GeolocationError::MissingDestination);
        }
        let timeout = Duration::from_secs(GeolocationConfig::current().timeout_seconds().saturating_mul(12));
        let url = with_query(
            config.download_url.clone(),
            &query(&[
                ("edition_id", Some(&edition)),
                ("license_key", Some(&license_key)),
                ("suffix", Some("tar.gz")),
            ]),
        );
        let archive = download(&url, timeout)
            .await
            .map_err(|reason| GeolocationError::DownloadFailed {
                reason: redact(&reason, &[Some(&license_key)]),
            })?;
        let target = destination.clone();
        tokio::task::spawn_blocking(move || extract(&archive, &edition, Path::new(&target)))
            .await
            .map_err(|error| GeolocationError::UnpackFailed {
                reason: error.to_string(),
            })?
            .map_err(|reason| GeolocationError::UnpackFailed { reason })?;
        Ok(destination)
    }
}

async fn download(url: &str, timeout: Duration) -> Result<Vec<u8>, String> {
    if Context::current().is_none() {
        return Err(GeolocationError::NoApplication.to_string());
    }
    let read = async {
        let response = client::get(url).stream().await.map_err(|error| error.to_string())?;
        if !response.successful() {
            return Err(format!("HTTP {} for {url}", response.status().as_u16()));
        }
        let mut body = Vec::new();
        let mut chunks = response.chunks();
        while let Some(chunk) = chunks.next().await {
            let chunk = chunk.map_err(|error| error.to_string())?;
            if body.len() + chunk.len() > MAX_DOWNLOAD_BYTES {
                return Err(format!("the download is larger than {MAX_DOWNLOAD_BYTES} bytes"));
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    };
    tokio::time::timeout(timeout, read)
        .await
        .map_err(|_| format!("the download timed out after {} seconds", timeout.as_secs()))?
}

/// Unpacks the archive's `.mmdb` (the edition's own file, else the first one) to `destination`.
fn extract(archive: &[u8], edition: &str, destination: &Path) -> Result<(), String> {
    if let Some(directory) = destination
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
    {
        fs::create_dir_all(directory)
            .map_err(|_| format!("Unable to create the directory [{}].", directory.display()))?;
    }
    let tar_path = std::env::temp_dir().join(format!("mmdb{}.tar", random()));
    let result = unpack(archive, edition, destination, &tar_path);
    let _ = fs::remove_file(&tar_path);
    result
}

fn unpack(archive: &[u8], edition: &str, destination: &Path, tar_path: &Path) -> Result<(), String> {
    let tar_file = File::options()
        .write(true)
        .create_new(true)
        .open(tar_path)
        .map_err(|_| format!("Unable to write the unpacked archive to [{}].", tar_path.display()))?;
    let mut writer = BufWriter::new(tar_file);
    archive::gunzip(archive, &mut writer)?;
    writer
        .flush()
        .map_err(|_| format!("Unable to write the unpacked archive to [{}].", tar_path.display()))?;
    drop(writer);

    let mut tar = archive::open(tar_path)?;
    let entries = archive::entries(&mut tar)?;
    let expected = format!("{edition}.mmdb");
    let member = entries
        .iter()
        .find(|entry| entry.file_name() == expected)
        // PHP's `str_ends_with`: case-sensitive.
        .or_else(|| entries.iter().find(|entry| has_mmdb_suffix(entry.file_name())))
        .ok_or_else(|| format!("No .mmdb file was found inside the [{edition}] archive."))?;

    let temporary = PathBuf::from(format!("{}.tmp{}", destination.display(), random()));
    let written = (|| {
        let mut out = File::create(&temporary).ok()?;
        let copied = archive::copy_entry(&mut tar, member, &mut out).ok()?;
        out.sync_all().ok()?;
        Some(copied)
    })();
    if written != Some(member.size) {
        let _ = fs::remove_file(&temporary);
        return Err(format!("Unable to write the database to [{}].", temporary.display()));
    }
    if fs::rename(&temporary, destination).is_err() {
        let _ = fs::remove_file(&temporary);
        return Err(format!(
            "Unable to move the database into place at [{}].",
            destination.display()
        ));
    }
    Ok(())
}

#[allow(clippy::case_sensitive_file_extension_comparisons)] // PHP's `str_ends_with` is case-sensitive.
fn has_mmdb_suffix(name: &str) -> bool {
    name.ends_with(".mmdb")
}

fn random() -> String {
    laravel::str::random(8)
}
