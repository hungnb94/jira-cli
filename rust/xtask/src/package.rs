use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{SystemTime, UNIX_EPOCH};

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};

use crate::args::parse_strict_flags;

pub const TARGETS: [&str; 5] = [
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-pc-windows-msvc",
];

const SUMS_FILE: &str = "SHA256SUMS";

fn is_windows(target: &str) -> bool {
    target.contains("windows")
}

fn is_archive(name: &str) -> bool {
    name.ends_with(".tar.gz") || name.ends_with(".zip")
}

pub fn asset_name(target: &str) -> String {
    let extension = if is_windows(target) { "zip" } else { "tar.gz" };
    format!("jira-{target}.{extension}")
}

pub fn binary_name(target: &str) -> &'static str {
    if is_windows(target) {
        "jira.exe"
    } else {
        "jira"
    }
}

pub fn sums_file(entries: &[(String, String)]) -> String {
    let mut sorted: Vec<&(String, String)> = entries.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    sorted
        .iter()
        .map(|(name, hex)| format!("{hex}  {name}\n"))
        .collect()
}

pub fn release_asset_names() -> Vec<String> {
    TARGETS
        .iter()
        .map(|target| asset_name(target))
        .chain(std::iter::once(SUMS_FILE.to_string()))
        .collect()
}

pub fn missing_assets(existing: &[String]) -> Vec<String> {
    release_asset_names()
        .into_iter()
        .filter(|name| !existing.contains(name))
        .collect()
}

fn unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
}

pub fn tar_gz(name: &str, data: &[u8], mtime: u64) -> Result<Vec<u8>, String> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::default()));
    let mut header = tar::Header::new_ustar();
    header.set_size(data.len() as u64);
    header.set_mode(0o755);
    header.set_uid(0);
    header.set_gid(0);
    header.set_mtime(mtime);
    header.set_entry_type(tar::EntryType::Regular);
    builder
        .append_data(&mut header, name, data)
        .map_err(|e| format!("cannot write tar entry: {e}"))?;
    builder
        .into_inner()
        .and_then(GzEncoder::finish)
        .map_err(|e| format!("cannot finish tar.gz: {e}"))
}

fn civil_from_unix(seconds: u64) -> (u16, u8, u8, u8, u8, u8) {
    let days = (seconds / 86_400) as i64;
    let rest = seconds % 86_400;
    let shifted = days + 719_468;
    let era = shifted.div_euclid(146_097);
    let day_of_era = shifted.rem_euclid(146_097);
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + i64::from(month <= 2);
    (
        year as u16,
        month as u8,
        day as u8,
        (rest / 3_600) as u8,
        (rest % 3_600 / 60) as u8,
        (rest % 60) as u8,
    )
}

pub fn zip_archive(name: &str, data: &[u8], unix_time: u64) -> Result<Vec<u8>, String> {
    let (year, month, day, hour, minute, second) = civil_from_unix(unix_time);
    let mut options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .unix_permissions(0o755);
    if let Ok(modified) = zip::DateTime::from_date_and_time(year, month, day, hour, minute, second)
    {
        options = options.last_modified_time(modified);
    }
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    writer
        .start_file(name, options)
        .and_then(|()| writer.write_all(data).map_err(Into::into))
        .map_err(|e| format!("cannot write zip entry: {e}"))?;
    writer
        .finish()
        .map(std::io::Cursor::into_inner)
        .map_err(|e| format!("cannot finish zip: {e}"))
}

pub fn pack(target: &str, bin: &Path, out: &Path) -> Result<PathBuf, String> {
    let data = fs::read(bin).map_err(|e| format!("cannot read {}: {e}", bin.display()))?;
    let name = binary_name(target);
    let now = unix_seconds();
    let archive = if is_windows(target) {
        zip_archive(name, &data, now)?
    } else {
        tar_gz(name, &data, now)?
    };
    fs::create_dir_all(out).map_err(|e| format!("cannot create {}: {e}", out.display()))?;
    let path = out.join(asset_name(target));
    fs::write(&path, archive).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}

fn sha256_hex(path: &Path) -> Result<String, String> {
    let data = fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Ok(Sha256::digest(&data)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect())
}

pub fn sums(dir: &Path) -> Result<PathBuf, String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("cannot read {}: {e}", dir.display()))?;
    let names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_archive(name))
        .collect();
    if names.is_empty() {
        return Err(format!("No release archives in {}.", dir.display()));
    }
    let mut pairs = Vec::with_capacity(names.len());
    for name in names {
        let hex = sha256_hex(&dir.join(&name))?;
        pairs.push((name, hex));
    }
    let path = dir.join(SUMS_FILE);
    fs::write(&path, sums_file(&pairs))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    verify_sums(dir)?;
    Ok(path)
}

pub fn verify_sums(dir: &Path) -> Result<(), String> {
    let text = fs::read_to_string(dir.join(SUMS_FILE))
        .map_err(|e| format!("cannot read {SUMS_FILE}: {e}"))?;
    for line in text.trim().lines() {
        let (hex, name) = line.split_once("  ").unwrap_or((line, ""));
        let plain_name = Path::new(name).file_name().and_then(|n| n.to_str()) == Some(name);
        if !plain_name || sha256_hex(&dir.join(name))? != hex {
            return Err(format!("{SUMS_FILE} check failed for {name}."));
        }
    }
    Ok(())
}

fn required<'a>(
    flags: &'a std::collections::HashMap<String, String>,
    command: &str,
    keys: &[&str],
) -> Result<Vec<&'a String>, String> {
    keys.iter()
        .map(|key| {
            flags
                .get(*key)
                .ok_or_else(|| format!("{command} needs --{key}."))
        })
        .collect()
}

fn execute(argv: &[String]) -> Result<bool, String> {
    let (command, rest) = argv
        .split_first()
        .ok_or_else(|| "Unknown command ''. Use pack, sums, names or missing.".to_string())?;
    let flags = parse_strict_flags(rest)?;
    match command.as_str() {
        "pack" => {
            let values = required(&flags, "pack", &["target", "bin", "out"])?;
            let path = pack(values[0], Path::new(values[1]), Path::new(values[2]))?;
            println!("{}", path.display());
        }
        "sums" => {
            let values = required(&flags, "sums", &["dir"])?;
            let path = sums(Path::new(values[0]))?;
            let text = fs::read_to_string(&path)
                .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
            println!("{text}");
        }
        "names" => println!("{}", release_asset_names().join("\n")),
        "missing" => {
            let values = required(&flags, "missing", &["existing"])?;
            let text = fs::read_to_string(values[0])
                .map_err(|e| format!("cannot read {}: {e}", values[0]))?;
            let existing: Vec<String> = text
                .lines()
                .filter(|line| !line.is_empty())
                .map(str::to_string)
                .collect();
            let missing = missing_assets(&existing);
            if !missing.is_empty() {
                println!("{}", missing.join("\n"));
                return Ok(false);
            }
        }
        other => {
            return Err(format!(
                "Unknown command '{other}'. Use pack, sums, names or missing."
            ));
        }
    }
    Ok(true)
}

pub fn run(argv: &[String]) -> ExitCode {
    match execute(argv) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(message) => {
            eprintln!("[ERROR] {message}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn temp_dir(label: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "xtask-package-{label}-{}-{}",
            std::process::id(),
            unix_seconds()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn asset_name_uses_tar_gz_for_unix_and_zip_for_windows() {
        assert_eq!(
            asset_name("x86_64-unknown-linux-musl"),
            "jira-x86_64-unknown-linux-musl.tar.gz"
        );
        assert_eq!(
            asset_name("aarch64-apple-darwin"),
            "jira-aarch64-apple-darwin.tar.gz"
        );
        assert_eq!(
            asset_name("x86_64-pc-windows-msvc"),
            "jira-x86_64-pc-windows-msvc.zip"
        );
    }

    #[test]
    fn binary_name_adds_exe_only_on_windows() {
        assert_eq!(binary_name("x86_64-pc-windows-msvc"), "jira.exe");
        assert_eq!(binary_name("aarch64-unknown-linux-musl"), "jira");
    }

    #[test]
    fn sums_file_formats_sha256sum_lines_sorted_by_name() {
        let text = sums_file(&[
            ("b.zip".into(), "bb".into()),
            ("a.tar.gz".into(), "aa".into()),
        ]);
        assert_eq!(text, "aa  a.tar.gz\nbb  b.zip\n");
    }

    #[test]
    fn pack_writes_a_tar_gz_holding_only_an_executable_jira_at_the_root() {
        let dir = temp_dir("tar");
        let bin = dir.join("built-jira");
        fs::write(&bin, "#!/bin/sh\necho jira 0.0.0\n").unwrap();
        let out = dir.join("out");
        let path = pack("aarch64-apple-darwin", &bin, &out).unwrap();
        assert_eq!(path, out.join("jira-aarch64-apple-darwin.tar.gz"));

        let decoder = flate2::read::GzDecoder::new(fs::File::open(&path).unwrap());
        let mut archive = tar::Archive::new(decoder);
        let mut seen = Vec::new();
        for entry in archive.entries().unwrap() {
            let mut entry = entry.unwrap();
            let mut content = String::new();
            entry.read_to_string(&mut content).unwrap();
            seen.push((
                entry.path().unwrap().to_string_lossy().into_owned(),
                entry.header().mode().unwrap(),
                content,
            ));
        }
        assert_eq!(
            seen,
            [(
                "jira".to_string(),
                0o755,
                "#!/bin/sh\necho jira 0.0.0\n".to_string()
            )]
        );
    }

    #[test]
    fn pack_writes_a_zip_holding_only_jira_exe_at_the_root() {
        let dir = temp_dir("zip");
        let bin = dir.join("jira.exe");
        fs::write(&bin, "MZ binary").unwrap();
        let out = dir.join("out");
        let path = pack("x86_64-pc-windows-msvc", &bin, &out).unwrap();
        assert_eq!(path, out.join("jira-x86_64-pc-windows-msvc.zip"));

        let mut archive = zip::ZipArchive::new(fs::File::open(&path).unwrap()).unwrap();
        assert_eq!(archive.len(), 1);
        let mut entry = archive.by_index(0).unwrap();
        assert_eq!(entry.name().unwrap(), "jira.exe");
        let mut content = String::new();
        entry.read_to_string(&mut content).unwrap();
        assert_eq!(content, "MZ binary");
    }

    #[test]
    fn civil_time_matches_known_dates() {
        assert_eq!(civil_from_unix(0), (1970, 1, 1, 0, 0, 0));
        assert_eq!(civil_from_unix(1_709_210_096), (2024, 2, 29, 12, 34, 56));
    }

    #[test]
    fn sums_writes_a_sorted_sha256sums_that_verifies() {
        let dir = temp_dir("sums");
        fs::write(dir.join("jira-b.zip"), "b").unwrap();
        fs::write(dir.join("jira-a.tar.gz"), "a").unwrap();
        fs::write(dir.join("notes.txt"), "ignored").unwrap();
        let path = sums(&dir).unwrap();
        let text = fs::read_to_string(path).unwrap();
        let lines: Vec<&str> = text.trim().lines().collect();
        assert_eq!(
            lines,
            [
                "ca978112ca1bbdcafac231b39a23dc4da786eff8147c4e72b9807785afee48bb  jira-a.tar.gz",
                "3e23e8160039594a33894f6564e1b1348bbd7a0088d42c4acb73eeaed59c009d  jira-b.zip",
            ]
        );
        assert!(verify_sums(&dir).is_ok());
    }

    #[test]
    fn verify_sums_rejects_a_changed_archive() {
        let dir = temp_dir("tamper");
        fs::write(dir.join("jira-a.tar.gz"), "a").unwrap();
        sums(&dir).unwrap();
        fs::write(dir.join("jira-a.tar.gz"), "changed").unwrap();
        assert!(
            verify_sums(&dir)
                .unwrap_err()
                .contains("check failed for jira-a.tar.gz")
        );
    }

    #[test]
    fn sums_fails_when_the_directory_has_no_archives() {
        let dir = temp_dir("empty");
        assert!(sums(&dir).unwrap_err().contains("No release archives"));
    }

    #[test]
    fn names_lists_every_target_asset_and_sha256sums() {
        let names = release_asset_names();
        assert_eq!(names.len(), TARGETS.len() + 1);
        assert_eq!(names.last().map(String::as_str), Some("SHA256SUMS"));
        assert_eq!(names[0], asset_name(TARGETS[0]));
    }

    #[test]
    fn targets_match_the_build_matrix_in_release_assets_yml() {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../.github/workflows/release-assets.yml");
        let workflow = fs::read_to_string(path).unwrap();
        let mut matrix: Vec<&str> = workflow
            .lines()
            .filter_map(|line| line.trim_start().strip_prefix("- target: "))
            .map(str::trim)
            .collect();
        matrix.sort_unstable();
        let mut targets = TARGETS.to_vec();
        targets.sort_unstable();
        assert_eq!(matrix, targets);
    }

    #[test]
    fn missing_assets_is_empty_when_every_asset_is_present() {
        assert!(missing_assets(&release_asset_names()).is_empty());
    }

    #[test]
    fn missing_assets_lists_a_missing_archive_and_sha256sums() {
        let have: Vec<String> = release_asset_names()
            .into_iter()
            .filter(|name| name != "jira-aarch64-apple-darwin.tar.gz" && name != "SHA256SUMS")
            .collect();
        assert_eq!(
            missing_assets(&have),
            ["jira-aarch64-apple-darwin.tar.gz", "SHA256SUMS"]
        );
    }

    #[test]
    fn missing_assets_ignores_extra_assets() {
        let mut have = release_asset_names();
        have.push("notes.txt".into());
        assert!(missing_assets(&have).is_empty());
    }

    #[test]
    fn missing_command_exits_by_whether_assets_are_missing() {
        let dir = temp_dir("missing");
        let all = dir.join("all");
        fs::write(&all, release_asset_names().join("\n") + "\n\n").unwrap();
        let some = dir.join("some");
        fs::write(&some, release_asset_names()[2..].join("\n") + "\n").unwrap();
        let existing = |path: &Path| strings(&["missing", "--existing", path.to_str().unwrap()]);
        assert_eq!(execute(&existing(&all)), Ok(true));
        assert_eq!(execute(&existing(&some)), Ok(false));
    }

    #[test]
    fn commands_report_a_missing_flag() {
        assert_eq!(
            execute(&strings(&["missing"])).unwrap_err(),
            "missing needs --existing."
        );
        assert_eq!(
            execute(&strings(&["sums"])).unwrap_err(),
            "sums needs --dir."
        );
        assert!(
            execute(&strings(&["bogus"]))
                .unwrap_err()
                .contains("Unknown command 'bogus'")
        );
    }
}
