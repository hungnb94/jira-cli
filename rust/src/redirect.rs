use crate::ctx::{Http, RawResponse, Request, SendError};
use crate::http::without_query;

pub const REDIRECT_STATUSES: [u16; 5] = [301, 302, 303, 307, 308];
pub const MAX_REDIRECTS: usize = 5;

#[derive(Debug, PartialEq, Eq)]
pub enum RedirectError {
    MissingLocation,
    TooMany,
    Send(SendError),
    Other(String),
}

impl From<SendError> for RedirectError {
    fn from(error: SendError) -> Self {
        Self::Send(error)
    }
}

impl From<String> for RedirectError {
    fn from(message: String) -> Self {
        Self::Other(message)
    }
}

pub struct Followed {
    pub response: RawResponse,
    pub url: String,
}

/// Sends the request and follows redirects by hand. `allow` vets every redirect target, and the
/// credentials are dropped as soon as a hop leaves the origin of the previous URL.
pub fn follow(
    http: &dyn Http,
    request: Request,
    allow: impl Fn(&str) -> Result<(), String>,
) -> Result<Followed, RedirectError> {
    let mut url = request.url.to_string();
    let mut basic = request.basic;
    for _ in 0..=MAX_REDIRECTS {
        let response = http.send(Request {
            method: request.method,
            url: &url,
            basic,
            accept: request.accept,
            headers: request.headers,
            body: None,
        })?;
        if !REDIRECT_STATUSES.contains(&response.status) {
            return Ok(Followed { response, url });
        }
        let location = response
            .header("location")
            .filter(|location| !location.is_empty())
            .ok_or(RedirectError::MissingLocation)?;
        let next = resolve(&url, location);
        allow(&next)?;
        if origin_of(&next) != origin_of(&url) {
            basic = None;
        }
        url = next;
    }
    Err(RedirectError::TooMany)
}

struct Url<'a> {
    scheme: String,
    authority: &'a str,
    rest: &'a str,
}

fn split_url(url: &str) -> Url<'_> {
    let (scheme, after) = url.split_once("://").unwrap_or(("", url));
    let end = after.find(['/', '?', '#']).unwrap_or(after.len());
    Url {
        scheme: scheme.to_ascii_lowercase(),
        authority: &after[..end],
        rest: &after[end..],
    }
}

/// `URL.origin`: lowercase host, no credentials, no default port.
pub fn origin_of(url: &str) -> String {
    let parts = split_url(url);
    let host_and_port = parts
        .authority
        .rsplit_once('@')
        .map_or(parts.authority, |(_, host)| host)
        .to_ascii_lowercase();
    let default_port = if parts.scheme == "https" {
        ":443"
    } else {
        ":80"
    };
    let host = host_and_port
        .strip_suffix(default_port)
        .unwrap_or(&host_and_port);
    format!("{}://{host}", parts.scheme)
}

pub fn path_of(url: &str) -> String {
    let path = without_query(split_url(url).rest);
    if path.is_empty() { "/" } else { path }.to_string()
}

pub fn has_scheme(location: &str) -> bool {
    location.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

pub fn resolve(base: &str, location: &str) -> String {
    let parts = split_url(base);
    if location.starts_with('?') {
        return format!("{}{location}", without_query(base));
    }
    let joined = if has_scheme(location) {
        location.to_string()
    } else if location.starts_with("//") {
        format!("{}:{location}", parts.scheme)
    } else if location.starts_with('/') {
        format!("{}://{}{location}", parts.scheme, parts.authority)
    } else {
        let path = without_query(parts.rest);
        let directory = &path[..path.rfind('/').map_or(0, |at| at + 1)];
        let directory = if directory.is_empty() { "/" } else { directory };
        format!(
            "{}://{}{directory}{location}",
            parts.scheme, parts.authority
        )
    };
    let parts = split_url(&joined);
    let path_end = parts.rest.find(['?', '#']).unwrap_or(parts.rest.len());
    let (path, tail) = parts.rest.split_at(path_end);
    format!(
        "{}://{}{}{tail}",
        parts.scheme,
        parts.authority,
        remove_dot_segments(path)
    )
}

/// RFC 3986 section 5.2.4, which `new URL` applies to every resolved path.
fn remove_dot_segments(path: &str) -> String {
    let mut output: Vec<&str> = Vec::new();
    let segments: Vec<&str> = path.split('/').skip(1).collect();
    for (index, segment) in segments.iter().enumerate() {
        let last = index + 1 == segments.len();
        match *segment {
            "." => {}
            ".." => {
                output.pop();
            }
            other => {
                output.push(other);
                continue;
            }
        }
        if last {
            output.push("");
        }
    }
    format!("/{}", output.join("/"))
}
