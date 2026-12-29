use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{Cursor, Write};

use jira::ctx::{Http, RawResponse, Request, SendError};
use jira::update::archive::{extract_single, verify_sha256};
use jira::update::release::{asset_url, check_github_url, download, download_sums, latest_version};
use jira::update::target::{TARGETS, asset_name, binary_name};
use jira::update::version::Version;

type Reply = (u16, Vec<(String, String)>, Vec<u8>);

#[derive(Default)]
struct FakeHttp {
    replies: HashMap<String, Reply>,
    sent: RefCell<Vec<(String, bool)>>,
}

impl FakeHttp {
    fn reply(mut self, url: &str, status: u16, location: Option<&str>, body: &[u8]) -> Self {
        let headers = location
            .map(|value| vec![("Location".to_string(), value.to_string())])
            .unwrap_or_default();
        self.replies
            .insert(url.to_string(), (status, headers, body.to_vec()));
        self
    }
}

impl Http for FakeHttp {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        self.sent
            .borrow_mut()
            .push((request.url.to_string(), request.basic.is_some()));
        let (status, headers, body) = self
            .replies
            .get(request.url)
            .cloned()
            .ok_or_else(|| format!("no reply for {}", request.url))?;
        Ok(RawResponse {
            status,
            headers,
            body: Box::new(Cursor::new(body)),
        })
    }
}

fn v(text: &str) -> Version {
    Version::parse(text).unwrap()
}

#[test]
fn versions_parse_and_compare_numerically() {
    assert!(v("0.10.0") > v("0.9.9"));
    assert!(v("1.0.0") > v("0.99.99"));
    assert_eq!(v("1.2.3"), v("1.2.3"));
    assert_eq!(v("1.2.3").to_string(), "1.2.3");
    for bad in [
        "",
        "1.2",
        "1.2.3.4",
        "v1.2.3",
        "1.2.x",
        "1..3",
        "1.2.3-rc1",
        "-1.2.3",
        "+1.2.3",
    ] {
        assert!(Version::parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn asset_names_match_the_release_script() {
    assert_eq!(
        asset_name("aarch64-apple-darwin"),
        "jira-aarch64-apple-darwin.tar.gz"
    );
    assert_eq!(
        asset_name("x86_64-pc-windows-msvc"),
        "jira-x86_64-pc-windows-msvc.zip"
    );
    assert_eq!(binary_name("x86_64-pc-windows-msvc"), "jira.exe");
    assert_eq!(binary_name("x86_64-unknown-linux-musl"), "jira");
    assert_eq!(TARGETS.len(), 5);
}

#[test]
fn only_https_github_hosts_pass() {
    for url in [
        "https://github.com/a/b",
        "https://api.github.com/x",
        "https://objects.githubusercontent.com/x?sig=1",
        "https://release-assets.githubusercontent.com/x",
    ] {
        assert_eq!(check_github_url(url), Ok(()), "{url}");
    }
    for url in [
        "http://github.com/a",
        "https://evil.com/a",
        "https://github.com.evil.com/a",
        "https://evilgithub.com/a",
        "https://githubusercontent.com/a",
        "https://user@evil.com/a",
        "https://github.com:8443/a",
        "https://xgithubusercontent.com/a",
    ] {
        assert!(check_github_url(url).is_err(), "{url}");
    }
}

#[test]
fn sha256_must_match_the_named_line() {
    let sums = "b5bb9d8014a0f9b1d61e21e796d78dccdf1352f23cd32812f4850b878ae4944c  jira-a.tar.gz\n\
                aaaa  other.zip\n";
    assert_eq!(verify_sha256(b"foo\n", sums, "jira-a.tar.gz"), Ok(()));
    let error = verify_sha256(b"bar\n", sums, "jira-a.tar.gz").unwrap_err();
    assert!(
        error.starts_with("checksum mismatch for jira-a.tar.gz"),
        "{error}"
    );
    assert_eq!(
        verify_sha256(b"foo\n", sums, "jira-b.tar.gz"),
        Err("SHA256SUMS has no line for jira-b.tar.gz".to_string())
    );
}

fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (name, data) in entries {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o755);
        header.set_cksum();
        builder.append_data(&mut header, name, *data).unwrap();
    }
    let tar = builder.into_inner().unwrap();
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(&tar).unwrap();
    gz.finish().unwrap()
}

fn zip_of(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, data) in entries {
        writer
            .start_file(*name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn extracts_only_the_named_binary_from_tar_gz() {
    let archive = tar_gz(&[("README", b"hi"), ("jira", b"binary")]);
    assert_eq!(
        extract_single(&archive, "jira-x.tar.gz", "jira").unwrap(),
        b"binary"
    );
    assert_eq!(
        extract_single(&tar_gz(&[("dir/jira", b"nested")]), "jira-x.tar.gz", "jira"),
        Err("Archive has no jira".to_string())
    );
    assert!(extract_single(b"not gzip", "jira-x.tar.gz", "jira").is_err());
}

#[test]
fn extracts_only_the_named_binary_from_zip() {
    let archive = zip_of(&[("notes.txt", b"hi"), ("jira.exe", b"binary")]);
    assert_eq!(
        extract_single(&archive, "jira-x.zip", "jira.exe").unwrap(),
        b"binary"
    );
    assert_eq!(
        extract_single(&zip_of(&[("other.exe", b"x")]), "jira-x.zip", "jira.exe"),
        Err("Archive has no jira.exe".to_string())
    );
    assert!(extract_single(b"not zip", "jira-x.zip", "jira.exe").is_err());
}

#[test]
fn latest_version_reads_the_tag_after_the_redirect_without_credentials() {
    let http = FakeHttp::default()
        .reply(
            "https://github.com/hungnb94/jira-cli/releases/latest",
            302,
            Some("https://github.com/hungnb94/jira-cli/releases/tag/0.7.1"),
            b"",
        )
        .reply(
            "https://github.com/hungnb94/jira-cli/releases/tag/0.7.1",
            200,
            None,
            b"<html>",
        );
    assert_eq!(latest_version(&http).unwrap(), v("0.7.1"));
    assert!(http.sent.borrow().iter().all(|(_, basic)| !basic));
}

#[test]
fn latest_version_rejects_a_redirect_to_another_host() {
    let http = FakeHttp::default().reply(
        "https://github.com/hungnb94/jira-cli/releases/latest",
        302,
        Some("https://evil.com/releases/tag/9.9.9"),
        b"",
    );
    assert!(latest_version(&http).unwrap_err().contains("evil.com"));
}

#[test]
fn download_follows_github_redirects_and_caps_http_errors() {
    let url = asset_url("0.7.1", "jira-a.tar.gz");
    let http = FakeHttp::default()
        .reply(
            &url,
            302,
            Some("https://objects.githubusercontent.com/a?sig=1"),
            b"",
        )
        .reply(
            "https://objects.githubusercontent.com/a?sig=1",
            200,
            None,
            b"data",
        )
        .reply(&asset_url("0.7.1", "SHA256SUMS"), 404, None, b"");
    assert_eq!(download(&http, &url).unwrap(), b"data");
    assert!(
        download_sums(&http, "0.7.1")
            .unwrap_err()
            .contains("HTTP 404")
    );
    assert!(download(&http, "https://evil.com/x").is_err());
    assert!(http.sent.borrow().iter().all(|(_, basic)| !basic));
}
