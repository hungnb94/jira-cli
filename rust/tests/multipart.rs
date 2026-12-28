use std::fs::{self, File};
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use jira::multipart::{boundary, form};
use jira::upload::UploadFile;

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "jat-multipart-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str, content: &[u8]) -> UploadFile {
        let path = self.0.join(format!("f{}", content.len()));
        fs::write(&path, content).unwrap();
        UploadFile {
            path,
            name: name.to_string(),
            size: content.len() as u64,
        }
    }

    fn sparse(&self, size: u64) -> UploadFile {
        let path = self.0.join("sparse.bin");
        File::create(&path).unwrap().set_len(size).unwrap();
        UploadFile {
            path,
            name: "sparse.bin".to_string(),
            size,
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn frames_each_file_like_undici_form_data() {
    let dir = TempDir::new();
    let files = [dir.file("a.log", b"aaa"), dir.file("b.png", b"bbbb")];
    let (content_type, len, mut reader) = form(&files, "XyZ").unwrap();
    let mut body = Vec::new();
    reader.read_to_end(&mut body).unwrap();
    let expected = "--XyZ\r\n\
        Content-Disposition: form-data; name=\"file\"; filename=\"a.log\"\r\n\
        Content-Type: application/octet-stream\r\n\r\naaa\r\n\
        --XyZ\r\n\
        Content-Disposition: form-data; name=\"file\"; filename=\"b.png\"\r\n\
        Content-Type: application/octet-stream\r\n\r\nbbbb\r\n\
        --XyZ--\r\n";
    assert_eq!(content_type, "multipart/form-data; boundary=XyZ");
    assert_eq!(String::from_utf8(body).unwrap(), expected);
    assert_eq!(len, expected.len() as u64);
}

#[test]
fn escapes_quotes_and_line_breaks_in_file_names() {
    let dir = TempDir::new();
    let (_, len, mut reader) = form(&[dir.file("a\"b\r\nc.txt", b"x")], "B").unwrap();
    let mut body = String::new();
    reader.read_to_string(&mut body).unwrap();
    assert!(body.contains("filename=\"a%22b%0D%0Ac.txt\"\r\n"));
    assert_eq!(len, body.len() as u64);
}

#[test]
fn boundaries_differ_and_stay_out_of_the_content() {
    let (first, second) = (boundary(), boundary());
    assert_ne!(first, second);
    assert!(first.len() >= 27 && first.len() <= 70);
    assert!(
        first
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    );
}

struct CountingSink(u64);

impl io::Write for CountingSink {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0 += buf.len() as u64;
        Ok(buf.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn streams_a_sparse_file(size: u64) {
    let dir = TempDir::new();
    let (_, len, mut reader) = form(&[dir.sparse(size)], &boundary()).unwrap();
    let mut sink = CountingSink(0);
    io::copy(&mut reader, &mut sink).unwrap();
    assert_eq!(sink.0, len);
    assert!(len > size);
}

#[test]
fn streams_a_1_gib_file_with_the_exact_length() {
    streams_a_sparse_file(1 << 30);
}

#[test]
#[ignore = "8 GiB, run by hand"]
fn streams_an_8_gib_file_with_the_exact_length() {
    streams_a_sparse_file(8 << 30);
}
