//! Unpacking a MaxMind download (`.tar.gz`): gzip (multi-member, CRC-checked) on `miniz_oxide`,
//! and a tar reader for the plain, GNU long-name and PAX forms. Both are hand-written (plan D12)
//! and bounded, and they run on a blocking thread.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

use crc::{CRC_32_ISO_HDLC, Crc};
use miniz_oxide::inflate::stream::{InflateState, inflate};
use miniz_oxide::{DataFormat, MZError, MZFlush, MZStatus};

pub(crate) const NOT_GZIP: &str = "The downloaded archive is not valid gzip data.";
const NOT_DECOMPRESSED: &str = "The downloaded archive could not be decompressed.";
const NOT_TAR: &str = "The downloaded archive is not a valid tar file.";
const TOO_LARGE: &str = "The downloaded archive unpacks to more than the largest database read.";

/// The most bytes a download may unpack to: the reader's 1 GiB `.mmdb` cap plus room for the
/// tar headers and the licence files beside it. Deflate reaches ~1000:1, so without it a broken
/// or hostile download endpoint could fill the disk.
pub(crate) const MAX_UNPACKED_BYTES: u64 = (1 << 30) + (16 << 20);

const GZIP_MAGIC: [u8; 2] = [0x1f, 0x8b];
const CRC32: Crc<u32> = Crc::<u32>::new(&CRC_32_ISO_HDLC);
const BLOCK: u64 = 512;

/// The most entries a tar archive may hold.
const MAX_ENTRIES: usize = 10_000;

/// The longest GNU long name or PAX header block read.
const MAX_HEADER_BYTES: u64 = 64 * 1024;

/// Decompresses `gzip` into `out`: every member, in order; bytes after the last member that
/// don't start another one are ignored, as zlib's `gzread` does.
pub(crate) fn gunzip(gzip: &[u8], out: &mut impl Write) -> Result<(), String> {
    gunzip_at_most(gzip, out, MAX_UNPACKED_BYTES)
}

/// [`gunzip`], stopping once more than `limit` bytes (over every member) would be written.
pub(crate) fn gunzip_at_most(gzip: &[u8], out: &mut impl Write, limit: u64) -> Result<(), String> {
    if !gzip.starts_with(&GZIP_MAGIC) {
        return Err(NOT_GZIP.to_owned());
    }
    let mut position = 0;
    let mut budget = limit;
    while gzip.get(position..).is_some_and(|rest| rest.starts_with(&GZIP_MAGIC)) {
        position = member(gzip, position, out, &mut budget).map_err(|error| match error {
            Inflate::TooLarge => TOO_LARGE.to_owned(),
            Inflate::Corrupt => NOT_DECOMPRESSED.to_owned(),
        })?;
    }
    Ok(())
}

/// Why a member could not be inflated.
enum Inflate {
    Corrupt,
    TooLarge,
}

impl From<()> for Inflate {
    fn from((): ()) -> Self {
        Self::Corrupt
    }
}

/// One gzip member starting at `start`; the offset after it. `budget` is what may still be
/// written.
fn member(gzip: &[u8], start: usize, out: &mut impl Write, budget: &mut u64) -> Result<usize, Inflate> {
    let header = gzip.get(start..start + 10).ok_or(())?;
    if header[2] != 8 {
        return Err(Inflate::Corrupt);
    }
    let flags = header[3];
    let mut position = start + 10;
    if flags & 0x04 != 0 {
        let length = gzip.get(position..position + 2).ok_or(())?;
        position += 2 + usize::from(u16::from_le_bytes([length[0], length[1]]));
    }
    for flag in [0x08, 0x10] {
        if flags & flag != 0 {
            let end = gzip
                .get(position..)
                .ok_or(())?
                .iter()
                .position(|byte| *byte == 0)
                .ok_or(())?;
            position += end + 1;
        }
    }
    if flags & 0x02 != 0 {
        position += 2;
    }
    let mut state = InflateState::new_boxed(DataFormat::Raw);
    let mut buffer = vec![0_u8; 1 << 20];
    let mut digest = CRC32.digest();
    let mut size: u32 = 0;
    loop {
        let input = gzip.get(position..).ok_or(())?;
        let result = inflate(&mut state, input, &mut buffer, MZFlush::None);
        position += result.bytes_consumed;
        let written = buffer.get(..result.bytes_written).ok_or(())?;
        let length = u64::try_from(written.len()).map_err(|_| ())?;
        *budget = budget.checked_sub(length).ok_or(Inflate::TooLarge)?;
        digest.update(written);
        // ISIZE is the length modulo 2^32.
        size = size.wrapping_add(u32::try_from(result.bytes_written).map_err(|_| ())?);
        out.write_all(written).map_err(|_| ())?;
        match result.status {
            Ok(MZStatus::StreamEnd) => break,
            Ok(_) | Err(MZError::Buf) if result.bytes_consumed > 0 || result.bytes_written > 0 => {}
            _ => return Err(Inflate::Corrupt),
        }
    }
    let trailer = gzip.get(position..position + 8).ok_or(())?;
    let crc = u32::from_le_bytes([trailer[0], trailer[1], trailer[2], trailer[3]]);
    let length = u32::from_le_bytes([trailer[4], trailer[5], trailer[6], trailer[7]]);
    if crc != digest.finalize() || length != size {
        return Err(Inflate::Corrupt);
    }
    Ok(position + 8)
}

/// A regular file inside a tar archive.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    /// Its path in the archive.
    pub path: String,
    /// Where its data starts.
    pub offset: u64,
    /// Its size in bytes.
    pub size: u64,
}

impl Entry {
    /// The last path component.
    pub fn file_name(&self) -> &str {
        self.path.trim_end_matches('/').rsplit('/').next().unwrap_or_default()
    }
}

/// Every regular file in the tar archive, ordered by path (as PHP's archive iterator lists
/// them).
pub(crate) fn entries(tar: &mut (impl Read + Seek)) -> Result<Vec<Entry>, String> {
    let invalid = |_| NOT_TAR.to_owned();
    let length = tar.seek(SeekFrom::End(0)).map_err(invalid)?;
    let mut position = 0_u64;
    let mut files = Vec::new();
    let mut long_name: Option<String> = None;
    let mut blocks = 0;
    while position + BLOCK <= length {
        blocks += 1;
        if blocks > MAX_ENTRIES * 2 {
            return Err(NOT_TAR.to_owned());
        }
        let mut header = [0_u8; 512];
        tar.seek(SeekFrom::Start(position)).map_err(invalid)?;
        tar.read_exact(&mut header).map_err(invalid)?;
        if header.iter().all(|byte| *byte == 0) {
            break;
        }
        verify_checksum(&header)?;
        let size = number(&header[124..136]).ok_or_else(|| NOT_TAR.to_owned())?;
        let data = position + BLOCK;
        let end = data
            .checked_add(size)
            .filter(|end| *end <= length)
            .ok_or_else(|| NOT_TAR.to_owned())?;
        match header[156] {
            b'L' | b'x' => {
                if size > MAX_HEADER_BYTES {
                    return Err(NOT_TAR.to_owned());
                }
                let mut block = vec![0_u8; usize::try_from(size).map_err(|_| NOT_TAR.to_owned())?];
                tar.read_exact(&mut block).map_err(invalid)?;
                long_name = if header[156] == b'L' {
                    Some(c_string(&block))
                } else {
                    pax_path(&block).or(long_name)
                };
            }
            b'0' | 0 | b'7' => {
                let path = long_name.take().unwrap_or_else(|| header_name(&header));
                files.push(Entry {
                    path,
                    offset: data,
                    size,
                });
            }
            _ => long_name = None,
        }
        position = end.div_ceil(BLOCK) * BLOCK;
    }
    files.sort_by(|left, right| left.path.split('/').cmp(right.path.split('/')));
    Ok(files)
}

/// Copies `entry`'s data from the archive into `out`; the number of bytes copied.
pub(crate) fn copy_entry(tar: &mut (impl Read + Seek), entry: &Entry, out: &mut impl Write) -> io::Result<u64> {
    tar.seek(SeekFrom::Start(entry.offset))?;
    io::copy(&mut tar.take(entry.size), out)
}

/// Opens a file for [`entries`] and [`copy_entry`].
pub(crate) fn open(path: &Path) -> Result<File, String> {
    File::open(path).map_err(|_| NOT_TAR.to_owned())
}

fn verify_checksum(header: &[u8; 512]) -> Result<(), String> {
    let expected = number(&header[148..156]).ok_or_else(|| NOT_TAR.to_owned())?;
    let actual: u64 = header
        .iter()
        .enumerate()
        .map(|(index, byte)| {
            if (148..156).contains(&index) {
                32
            } else {
                u64::from(*byte)
            }
        })
        .sum();
    if expected == actual {
        Ok(())
    } else {
        Err(NOT_TAR.to_owned())
    }
}

/// An octal header number (NUL- or space-terminated), or a base-256 one (top bit set).
fn number(field: &[u8]) -> Option<u64> {
    if field.first().is_some_and(|first| first & 0x80 != 0) {
        return field
            .iter()
            .skip(1)
            .try_fold(u64::from(field[0] & 0x7f), |value, byte| {
                value.checked_mul(256).map(|value| value | u64::from(*byte))
            });
    }
    let text: String = field
        .iter()
        .map(|byte| char::from(*byte))
        .take_while(|character| *character != '\0')
        .collect();
    let text = text.trim();
    if text.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(text, 8).ok()
}

fn header_name(header: &[u8; 512]) -> String {
    let name = c_string(&header[0..100]);
    // POSIX ustar splits a long path into a prefix and a name.
    if &header[257..263] == b"ustar\0" {
        let prefix = c_string(&header[345..500]);
        if !prefix.is_empty() {
            return format!("{prefix}/{name}");
        }
    }
    name
}

fn c_string(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

/// The `path` record of a PAX header block (`"<length> path=<value>\n"` records).
fn pax_path(block: &[u8]) -> Option<String> {
    let mut rest = block;
    while !rest.is_empty() {
        let space = rest.iter().position(|byte| *byte == b' ')?;
        let length: usize = std::str::from_utf8(&rest[..space]).ok()?.parse().ok()?;
        let record = rest.get(space + 1..length)?;
        let record = record.strip_suffix(b"\n").unwrap_or(record);
        if let Some(path) = record.strip_prefix(b"path=") {
            return Some(String::from_utf8_lossy(path).into_owned());
        }
        rest = rest.get(length..)?;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use super::*;

    fn tar_header(name: &str, size: usize, kind: u8) -> Vec<u8> {
        let mut header = vec![0_u8; 512];
        header[..name.len()].copy_from_slice(name.as_bytes());
        header[100..107].copy_from_slice(b"0000644");
        header[124..135].copy_from_slice(format!("{size:011o}").as_bytes());
        header[156] = kind;
        header[257..263].copy_from_slice(b"ustar\0");
        header[148..156].copy_from_slice(b"        ");
        let sum: u32 = header.iter().map(|byte| u32::from(*byte)).sum();
        header[148..155].copy_from_slice(format!("{sum:06o}\0").as_bytes());
        header
    }

    fn padded(data: &[u8]) -> Vec<u8> {
        let mut block = data.to_vec();
        block.resize(data.len().div_ceil(512) * 512, 0);
        block
    }

    #[test]
    fn reads_long_names_pax_paths_and_base_256_sizes() {
        let long = format!("{}/GeoLite2-City.mmdb", "d".repeat(120));
        // "19 path=x/pax.mmdb\n": the record's length counts its own digits and space.
        let record = "path=x/pax.mmdb\n";
        let pax = format!("{} {record}", record.len() + 3);
        let mut tar = Vec::new();
        tar.extend(tar_header("././@LongLink", long.len() + 1, b'L'));
        tar.extend(padded(format!("{long}\0").as_bytes()));
        tar.extend(tar_header("ignored", 3, b'0'));
        tar.extend(padded(b"abc"));
        tar.extend(tar_header("PaxHeader", pax.len(), b'x'));
        tar.extend(padded(pax.as_bytes()));
        tar.extend(tar_header("ignored-too", 2, 0));
        tar.extend(padded(b"de"));
        tar.extend(tar_header("dir/", 0, b'5'));
        tar.extend(vec![0_u8; 1024]);
        let files = entries(&mut Cursor::new(tar.clone())).unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0].path, long);
        assert_eq!(files[0].file_name(), "GeoLite2-City.mmdb");
        assert_eq!(files[1].path, "x/pax.mmdb");
        let mut out = Vec::new();
        copy_entry(&mut Cursor::new(tar), &files[0], &mut out).unwrap();
        assert_eq!(out, b"abc");
        assert_eq!(number(&[0x80, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0]), Some(256));
        assert_eq!(number(b"   \0"), Some(0));
        assert_eq!(pax_path(b"5 a=\n"), None);
    }

    #[test]
    fn refuses_a_bad_checksum_and_a_short_archive() {
        let mut header = tar_header("a.mmdb", 1, b'0');
        header[0] = b'b';
        assert_eq!(entries(&mut Cursor::new(header)).unwrap_err(), NOT_TAR);
        let mut short = tar_header("a.mmdb", 4096, b'0');
        short.extend(vec![0_u8; 512]);
        assert_eq!(entries(&mut Cursor::new(short)).unwrap_err(), NOT_TAR);
    }

    fn gzip(data: &[u8]) -> Vec<u8> {
        let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255];
        out.extend(miniz_oxide::deflate::compress_to_vec(data, 6));
        out.extend(CRC32.checksum(data).to_le_bytes());
        out.extend(u32::try_from(data.len()).unwrap().to_le_bytes());
        out
    }

    /// A gzip bomb (deflate reaches ~1000:1) stops at the cap instead of filling the disk; the
    /// cap counts every member together.
    #[test]
    fn stops_inflating_past_the_cap() {
        let zeros = vec![0_u8; 3 << 20];
        let bomb = gzip(&zeros);
        assert!(bomb.len() < 64 * 1024);
        let mut out = Vec::new();
        assert_eq!(gunzip_at_most(&bomb, &mut out, 1 << 20).unwrap_err(), TOO_LARGE);
        assert!(out.len() <= 1 << 20, "{}", out.len());
        let mut twice = gzip(&zeros[..1 << 19]);
        twice.extend(gzip(&zeros[..=(1 << 19)]));
        let mut out = Vec::new();
        assert_eq!(gunzip_at_most(&twice, &mut out, 1 << 20).unwrap_err(), TOO_LARGE);
        let mut out = Vec::new();
        gunzip_at_most(&bomb, &mut out, 3 << 20).unwrap();
        assert_eq!(out.len(), 3 << 20);
        const { assert!(MAX_UNPACKED_BYTES > 1 << 30) };
    }

    #[test]
    fn refuses_corrupt_gzip() {
        let mut out = Vec::new();
        assert_eq!(gunzip(b"PK", &mut out).unwrap_err(), NOT_GZIP);
        assert_eq!(
            gunzip(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 3, 0xff], &mut out).unwrap_err(),
            NOT_DECOMPRESSED
        );
        assert_eq!(
            gunzip(&[0x1f, 0x8b, 9, 0, 0, 0, 0, 0, 0, 3], &mut out).unwrap_err(),
            NOT_DECOMPRESSED
        );
    }
}
