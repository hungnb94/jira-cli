use std::io::Read;

use crate::ctx::{Http, Request};
use crate::redirect::{self, RedirectError, origin_of};
use crate::update::version::Version;

pub const REPO: &str = "hungnb94/jira-cli";
pub const MAX_ASSET_BYTES: u64 = 100 * 1024 * 1024;
const MAX_SUMS_BYTES: u64 = 1024 * 1024;

pub fn latest_url() -> String {
    format!("https://github.com/{REPO}/releases/latest")
}

pub fn asset_url(tag: &str, asset: &str) -> String {
    format!("https://github.com/{REPO}/releases/download/{tag}/{asset}")
}

/// Only HTTPS to GitHub hosts, with no credentials and no custom port.
pub fn check_github_url(url: &str) -> Result<(), String> {
    let origin = origin_of(url);
    let host = origin.strip_prefix("https://").unwrap_or_default();
    let allowed = matches!(host, "github.com" | "api.github.com")
        || host
            .strip_suffix(".githubusercontent.com")
            .is_some_and(|sub| !sub.is_empty());
    if allowed {
        Ok(())
    } else {
        Err(format!("Refusing non-GitHub URL: {origin}"))
    }
}

fn describe(url: &str, error: RedirectError) -> String {
    match error {
        RedirectError::MissingLocation => format!("Redirect without Location for {url}"),
        RedirectError::TooMany => format!("Too many redirects for {url}"),
        RedirectError::Other(message) => message,
    }
}

/// Requests carry no credentials: `basic` is never set.
fn fetch(http: &dyn Http, url: &str, max_bytes: u64) -> Result<(String, Vec<u8>), String> {
    check_github_url(url)?;
    let followed = redirect::follow(http, Request::get(url, None, "*/*"), check_github_url)
        .map_err(|error| describe(url, error))?;
    let status = followed.response.status;
    if !(200..300).contains(&status) {
        return Err(format!("GET {url} failed (HTTP {status})"));
    }
    let mut bytes = Vec::new();
    followed
        .response
        .body
        .take(max_bytes + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("GET {url} failed: {error}"))?;
    if bytes.len() as u64 > max_bytes {
        return Err(format!("GET {url} failed: body exceeds {max_bytes} bytes"));
    }
    Ok((followed.url, bytes))
}

pub fn download(http: &dyn Http, url: &str) -> Result<Vec<u8>, String> {
    fetch(http, url, MAX_ASSET_BYTES).map(|(_, bytes)| bytes)
}

pub fn download_sums(http: &dyn Http, tag: &str) -> Result<String, String> {
    let (_, bytes) = fetch(http, &asset_url(tag, "SHA256SUMS"), MAX_SUMS_BYTES)?;
    String::from_utf8(bytes).map_err(|_| "SHA256SUMS is not valid UTF-8".to_string())
}

/// `releases/latest` redirects to `releases/tag/<tag>`; the tag is read from the final URL.
pub fn latest_version(http: &dyn Http) -> Result<Version, String> {
    let url = latest_url();
    check_github_url(&url)?;
    let followed = redirect::follow(http, Request::get(&url, None, "*/*"), check_github_url)
        .map_err(|error| describe(&url, error))?;
    let status = followed.response.status;
    if !(200..300).contains(&status) {
        return Err(format!("GET {url} failed (HTTP {status})"));
    }
    let path = crate::redirect::path_of(&followed.url);
    let tag = path
        .rsplit_once("/releases/tag/")
        .map(|(_, tag)| tag.trim_end_matches('/'))
        .ok_or_else(|| format!("Could not read the latest version from {url}"))?;
    Version::parse(tag)
}
