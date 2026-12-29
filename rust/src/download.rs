use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde::Serialize;

use crate::api::attachments::{Attachment, AttachmentClient};
use crate::format::{js_number, js_to_string};
use crate::safe_name::safe_file_name;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DownloadStatus {
    Downloaded,
    Exists,
    Skipped,
    Failed,
}

impl DownloadStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Downloaded => "downloaded",
            Self::Exists => "exists",
            Self::Skipped => "skipped",
            Self::Failed => "failed",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DownloadResult {
    #[serde(flatten)]
    pub attachment: Attachment,
    pub status: DownloadStatus,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

pub trait AttachmentSource {
    fn list_attachments(&self, key: &str) -> Result<Vec<Attachment>, String>;
    fn open_attachment(&self, id: &str) -> Result<Box<dyn Read>, String>;
}

impl AttachmentSource for AttachmentClient<'_> {
    fn list_attachments(&self, key: &str) -> Result<Vec<Attachment>, String> {
        AttachmentClient::list_attachments(self, key)
    }

    fn open_attachment(&self, id: &str) -> Result<Box<dyn Read>, String> {
        AttachmentClient::open_attachment(self, id)
    }
}

pub struct DownloadOptions<'a> {
    pub out_dir: &'a Path,
    pub filter: Option<&'a str>,
    pub max_bytes: f64,
}

pub fn select_attachments(attachments: Vec<Attachment>, filter: Option<&str>) -> Vec<Attachment> {
    match filter.filter(|filter| !filter.is_empty()) {
        None => attachments,
        Some(filter) => {
            let needle = filter.to_lowercase();
            attachments
                .into_iter()
                .filter(|a| a.filename_text().to_lowercase().contains(&needle))
                .collect()
        }
    }
}

pub fn download_attachments(
    source: &dyn AttachmentSource,
    key: &str,
    options: &DownloadOptions,
) -> Result<Vec<DownloadResult>, String> {
    let selected = select_attachments(source.list_attachments(key)?, options.filter);
    if !selected.is_empty() {
        create_private_dir(options.out_dir).map_err(|error| error.to_string())?;
    }
    Ok(selected
        .into_iter()
        .map(|attachment| download_one(source, attachment, options))
        .collect())
}

fn create_private_dir(dir: &Path) -> io::Result<()> {
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

fn create_private_file(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

fn path_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

fn finish(attachment: Attachment, status: DownloadStatus) -> DownloadResult {
    DownloadResult {
        attachment,
        status,
        path: None,
        reason: None,
    }
}

fn at_path(attachment: Attachment, status: DownloadStatus, path: &Path) -> DownloadResult {
    DownloadResult {
        path: Some(path.to_string_lossy().into_owned()),
        ..finish(attachment, status)
    }
}

fn because(attachment: Attachment, status: DownloadStatus, reason: String) -> DownloadResult {
    DownloadResult {
        reason: Some(reason),
        ..finish(attachment, status)
    }
}

fn size_text(attachment: &Attachment) -> String {
    match &attachment.size {
        None => "undefined".to_string(),
        Some(serde_json::Value::String(text)) => text.clone(),
        Some(value) => value
            .as_f64()
            .map_or_else(|| value.to_string(), js_to_string),
    }
}

/// `attachment.size > maxBytes` in Node coerces a numeric string, while `formatSize` does not.
fn declared_size(attachment: &Attachment) -> f64 {
    match &attachment.size {
        Some(serde_json::Value::String(text)) => js_number(text),
        _ => attachment.size_bytes(),
    }
}

fn download_one(
    source: &dyn AttachmentSource,
    attachment: Attachment,
    options: &DownloadOptions,
) -> DownloadResult {
    let max_bytes = options.max_bytes;
    if declared_size(&attachment) > max_bytes {
        let reason = format!("size {} exceeds limit {max_bytes}", size_text(&attachment));
        return because(attachment, DownloadStatus::Skipped, reason);
    }
    let path: PathBuf = options
        .out_dir
        .join(safe_file_name(&attachment.id, &attachment.filename_text()));
    // Download into a `.part` file and only link it to the final name when complete, so an
    // interrupted run never leaves a truncated file that a later run reports as `exists`.
    let mut part_name = path.clone().into_os_string();
    part_name.push(".part");
    let part = PathBuf::from(part_name);
    let opened = path_exists(&path).and_then(|exists| {
        if exists {
            return Ok(None);
        }
        let _ = fs::remove_file(&part);
        create_private_file(&part).map(Some)
    });
    let mut file = match opened {
        Ok(Some(file)) => file,
        Ok(None) => return at_path(attachment, DownloadStatus::Exists, &path),
        Err(error) => return because(attachment, DownloadStatus::Failed, error.to_string()),
    };
    let written = write_capped(source, &attachment.id, &mut file, max_bytes);
    drop(file);
    let result = match written {
        Err(reason) => because(attachment, DownloadStatus::Failed, reason),
        Ok(()) => match fs::hard_link(&part, &path) {
            Ok(()) => at_path(attachment, DownloadStatus::Downloaded, &path),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                at_path(attachment, DownloadStatus::Exists, &path)
            }
            Err(error) => because(attachment, DownloadStatus::Failed, error.to_string()),
        },
    };
    let _ = fs::remove_file(&part);
    result
}

fn write_capped(
    source: &dyn AttachmentSource,
    id: &str,
    file: &mut File,
    max_bytes: f64,
) -> Result<(), String> {
    let body = source.open_attachment(id)?;
    let cap = max_bytes as u64;
    let copied =
        io::copy(&mut body.take(cap.saturating_add(1)), file).map_err(|error| error.to_string())?;
    if copied > cap {
        return Err(format!("download exceeds limit {max_bytes} bytes"));
    }
    Ok(())
}
