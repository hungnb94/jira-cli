use std::fs::File;
use std::io::{self, Cursor, Read};
use std::process;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::upload::UploadFile;

/// Unique per call without a random crate: clock, process id and a counter.
pub fn boundary() -> String {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    format!(
        "----formdata-jira-{nanos:x}-{:x}-{:x}",
        process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    )
}

/// Holds the parts in reverse so the current one is popped off the end once it is drained.
struct Concat(Vec<Box<dyn Read>>);

impl Read for Concat {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        while let Some(part) = self.0.last_mut() {
            match part.read(buf)? {
                0 if !buf.is_empty() => {
                    self.0.pop();
                }
                read => return Ok(read),
            }
        }
        Ok(0)
    }
}

/// Same escaping as undici's FormData serializer.
fn escape_filename(name: &str) -> String {
    name.replace('"', "%22")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

/// Streams the files from disk; the length comes from the sizes in `files`, so it is exact only
/// while no file changes size before it is sent.
pub fn form(files: &[UploadFile], boundary: &str) -> io::Result<(String, u64, Box<dyn Read>)> {
    let mut parts: Vec<Box<dyn Read>> = Vec::new();
    let mut len = 0;
    let mut text = |parts: &mut Vec<Box<dyn Read>>, bytes: String| {
        len += bytes.len() as u64;
        parts.push(Box::new(Cursor::new(bytes.into_bytes())));
    };
    for file in files {
        text(
            &mut parts,
            format!(
                "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"{}\"\r\nContent-Type: application/octet-stream\r\n\r\n",
                escape_filename(&file.name)
            ),
        );
        parts.push(Box::new(File::open(&file.path)?.take(file.size)));
        text(&mut parts, "\r\n".to_string());
    }
    text(&mut parts, format!("--{boundary}--\r\n"));
    let size: u64 = files.iter().map(|file| file.size).sum();
    parts.reverse();
    Ok((
        format!("multipart/form-data; boundary={boundary}"),
        len + size,
        Box::new(Concat(parts)),
    ))
}
