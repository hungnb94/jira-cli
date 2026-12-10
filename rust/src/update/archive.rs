use std::io::{Cursor, Read};

use flate2::read::GzDecoder;
use sha2::{Digest, Sha256};

const MAX_BINARY_BYTES: u64 = 200 * 1024 * 1024;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Same format as `sha256sum`: `<hex>  <name>` per line.
pub fn verify_sha256(data: &[u8], sums: &str, asset: &str) -> Result<(), String> {
    let expected = sums
        .lines()
        .filter_map(|line| line.split_once("  "))
        .find(|(_, name)| *name == asset)
        .map(|(sum, _)| sum.to_ascii_lowercase())
        .ok_or_else(|| format!("SHA256SUMS has no line for {asset}"))?;
    let actual = hex(&Sha256::digest(data));
    if actual == expected {
        Ok(())
    } else {
        Err(format!(
            "checksum mismatch for {asset} (expected {expected}, got {actual})"
        ))
    }
}

fn read_capped(reader: impl Read, name: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(MAX_BINARY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("Could not read {name} from the archive: {error}"))?;
    if bytes.len() as u64 > MAX_BINARY_BYTES {
        return Err(format!(
            "{name} in the archive exceeds {MAX_BINARY_BYTES} bytes"
        ));
    }
    Ok(bytes)
}

fn missing(name: &str) -> String {
    format!("Archive has no {name}")
}

fn extract_tar_gz(data: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let mut archive = tar::Archive::new(GzDecoder::new(data));
    let entries = archive
        .entries()
        .map_err(|error| format!("Could not read the archive: {error}"))?;
    for entry in entries {
        let entry = entry.map_err(|error| format!("Could not read the archive: {error}"))?;
        let is_binary = entry.header().entry_type().is_file()
            && entry
                .path()
                .is_ok_and(|path| path.as_os_str() == std::ffi::OsStr::new(name));
        if is_binary {
            return read_capped(entry, name);
        }
    }
    Err(missing(name))
}

fn extract_zip(data: &[u8], name: &str) -> Result<Vec<u8>, String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(data))
        .map_err(|error| format!("Could not read the archive: {error}"))?;
    let file = archive.by_name(name).map_err(|_| missing(name))?;
    if !file.is_file() {
        return Err(missing(name));
    }
    read_capped(file, name)
}

/// Reads the one file `name` into memory; nothing from the archive is written by its own path.
pub fn extract_single(data: &[u8], asset: &str, name: &str) -> Result<Vec<u8>, String> {
    if asset.ends_with(".zip") {
        extract_zip(data, name)
    } else {
        extract_tar_gz(data, name)
    }
}
