use std::fmt;
use std::io::Read;

use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::ctx::{Body, Http, RawResponse, Request};
use crate::http::{check_url, without_query};
use crate::multipart;
use crate::safe_name::printable;
use crate::upload::UploadFile;

const REDIRECT_STATUSES: [u16; 5] = [301, 302, 303, 307, 308];
const MAX_REDIRECTS: usize = 5;
const MAX_DETAIL_CHARS: usize = 300;
const MAX_DETAIL_BODY_BYTES: u64 = 16 * 1024;

/// `^[A-Z][A-Z0-9_]+-\d+$` from `src/jira-client.ts`.
pub fn check_issue_key(key: &str) -> Result<(), String> {
    let valid = key.split_once('-').is_some_and(|(project, number)| {
        let mut project = project.bytes();
        project
            .next()
            .is_some_and(|first| first.is_ascii_uppercase())
            && project.len() > 0
            && project
                .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
            && !number.is_empty()
            && number.bytes().all(|byte| byte.is_ascii_digit())
    });
    if valid {
        Ok(())
    } else {
        Err(format!("Invalid Jira key: {key}"))
    }
}

pub fn check_attachment_id(id: &str) -> Result<(), String> {
    if !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_digit()) {
        Ok(())
    } else {
        Err(format!("Invalid attachment id: {id}"))
    }
}

/// Fields other than `id` keep the raw JSON value so `--json` prints what Node prints, including
/// `null`, and leaves out what Jira left out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Attachment {
    #[serde(deserialize_with = "js_string")]
    pub id: String,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub filename: Option<Value>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub size: Option<Value>,
    #[serde(
        rename = "mimeType",
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub mime_type: Option<Value>,
    #[serde(
        default,
        deserialize_with = "present",
        skip_serializing_if = "Option::is_none"
    )]
    pub created: Option<Value>,
}

/// JavaScript's `String(value ?? '')`.
fn js_text(value: &Option<Value>) -> String {
    match value {
        None | Some(Value::Null) => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(other) => other.to_string(),
    }
}

impl Attachment {
    pub fn filename_text(&self) -> String {
        js_text(&self.filename)
    }

    pub fn mime_type_text(&self) -> String {
        js_text(&self.mime_type)
    }

    /// NaN when Jira sent no number, which `formatSize` prints as `?`.
    pub fn size_bytes(&self) -> f64 {
        self.size
            .as_ref()
            .and_then(Value::as_f64)
            .unwrap_or(f64::NAN)
    }
}

fn present<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Value>, D::Error> {
    Value::deserialize(deserializer).map(Some)
}

fn js_string<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::String(text) => text,
        other => other.to_string(),
    })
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
fn origin_of(url: &str) -> String {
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

fn path_of(url: &str) -> String {
    let path = without_query(split_url(url).rest);
    if path.is_empty() { "/" } else { path }.to_string()
}

fn has_scheme(location: &str) -> bool {
    location.split_once(':').is_some_and(|(scheme, _)| {
        scheme.starts_with(|c: char| c.is_ascii_alphabetic())
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
    })
}

fn resolve(base: &str, location: &str) -> String {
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

/// `HttpError` in `src/jira-client.ts`: origin and path only, never the query of a signed URL.
#[derive(Debug)]
pub struct HttpError {
    pub method: String,
    pub status: u16,
    pub url: String,
    pub detail: Option<String>,
}

impl fmt::Display for HttpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} {}{} -> HTTP {}",
            self.method,
            origin_of(&self.url),
            path_of(&self.url),
            self.status
        )?;
        match &self.detail {
            Some(detail) => write!(f, ": {detail}"),
            None => Ok(()),
        }
    }
}

#[derive(Debug)]
pub enum RequestError {
    Http(HttpError),
    Other(String),
}

impl fmt::Display for RequestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http(error) => error.fmt(f),
            Self::Other(message) => f.write_str(message),
        }
    }
}

impl From<RequestError> for String {
    fn from(error: RequestError) -> Self {
        error.to_string()
    }
}

/// Values of a JSON object in `Object.values` order: integer keys ascending, then the rest in
/// insertion order, with a repeated key keeping its first position and its last value.
struct JsValues(Vec<Value>);

fn array_index(key: &str) -> Option<u32> {
    let index: u32 = key.parse().ok()?;
    (index.to_string() == key && index != u32::MAX).then_some(index)
}

impl<'de> Deserialize<'de> for JsValues {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ValuesVisitor;
        impl<'de> Visitor<'de> for ValuesVisitor {
            type Value = JsValues;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("any JSON value")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<JsValues, A::Error> {
                let mut entries: Vec<(String, Value)> = Vec::new();
                while let Some((key, value)) = map.next_entry::<String, Value>()? {
                    match entries.iter_mut().find(|(seen, _)| *seen == key) {
                        Some(entry) => entry.1 = value,
                        None => entries.push((key, value)),
                    }
                }
                let (mut indexed, named): (Vec<_>, Vec<_>) = entries
                    .into_iter()
                    .partition(|(key, _)| array_index(key).is_some());
                indexed.sort_by_key(|(key, _)| array_index(key));
                Ok(JsValues(
                    indexed
                        .into_iter()
                        .chain(named)
                        .map(|(_, value)| value)
                        .collect(),
                ))
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<JsValues, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = seq.next_element()? {
                    values.push(value);
                }
                Ok(JsValues(values))
            }
            fn visit_unit<E: de::Error>(self) -> Result<JsValues, E> {
                Ok(JsValues(Vec::new()))
            }
            fn visit_bool<E: de::Error>(self, _: bool) -> Result<JsValues, E> {
                Ok(JsValues(Vec::new()))
            }
            fn visit_i64<E: de::Error>(self, _: i64) -> Result<JsValues, E> {
                Ok(JsValues(Vec::new()))
            }
            fn visit_u64<E: de::Error>(self, _: u64) -> Result<JsValues, E> {
                Ok(JsValues(Vec::new()))
            }
            fn visit_f64<E: de::Error>(self, _: f64) -> Result<JsValues, E> {
                Ok(JsValues(Vec::new()))
            }
            fn visit_str<E: de::Error>(self, _: &str) -> Result<JsValues, E> {
                Ok(JsValues(Vec::new()))
            }
        }
        deserializer.deserialize_any(ValuesVisitor)
    }
}

/// The message fields of a Jira error body, read like the destructuring in `src/jira-error.ts`.
#[derive(Default)]
struct ErrorBody {
    message: Option<Value>,
    error_messages: Option<Value>,
    errors: Option<JsValues>,
}

impl<'de> Deserialize<'de> for ErrorBody {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct BodyVisitor;
        impl<'de> Visitor<'de> for BodyVisitor {
            type Value = ErrorBody;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a JSON object")
            }
            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<ErrorBody, A::Error> {
                let mut body = ErrorBody::default();
                while let Some(key) = map.next_key::<String>()? {
                    match key.as_str() {
                        "message" => body.message = Some(map.next_value()?),
                        "errorMessages" => body.error_messages = Some(map.next_value()?),
                        "errors" => body.errors = Some(map.next_value()?),
                        _ => {
                            map.next_value::<IgnoredAny>()?;
                        }
                    }
                }
                Ok(body)
            }
        }
        deserializer.deserialize_map(BodyVisitor)
    }
}

/// Port of `readErrorDetail` in `src/jira-error.ts`.
pub fn read_error_detail(response: RawResponse) -> Option<String> {
    if !response.header("content-type")?.contains("json") {
        return None;
    }
    let mut bytes = Vec::new();
    response
        .body
        .take(MAX_DETAIL_BODY_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_DETAIL_BODY_BYTES {
        return None;
    }
    let body: ErrorBody = serde_json::from_str(&String::from_utf8_lossy(&bytes)).ok()?;
    let error_messages = match body.error_messages {
        Some(Value::Array(items)) => items,
        _ => Vec::new(),
    };
    let messages: Vec<String> = body
        .message
        .into_iter()
        .chain(error_messages)
        .chain(body.errors.map(|values| values.0).unwrap_or_default())
        .filter_map(|value| match value {
            Value::String(text) if !text.is_empty() => Some(text),
            _ => None,
        })
        .collect();
    if messages.is_empty() {
        return None;
    }
    Some(
        printable(&messages.join("; "))
            .chars()
            .take(MAX_DETAIL_CHARS)
            .collect(),
    )
}

fn is_ok(status: u16) -> bool {
    (200..300).contains(&status)
}

pub struct JiraClient<'a> {
    http: &'a dyn Http,
    api_base: String,
    email: String,
    token: String,
}

impl<'a> JiraClient<'a> {
    pub fn new(
        http: &'a dyn Http,
        api_base: &str,
        email: &str,
        token: &str,
    ) -> Result<Self, String> {
        let api_base = api_base.trim_end_matches('/');
        check_url(api_base)?;
        Ok(Self {
            http,
            api_base: api_base.to_string(),
            email: email.to_string(),
            token: token.to_string(),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.api_base)
    }

    /// Never follows a redirect: Authorization must not leave the API origin.
    fn send_checked(&self, request: Request) -> Result<RawResponse, RequestError> {
        let method = request.method.to_string();
        let url = request.url.to_string();
        let response = self.http.send(request).map_err(RequestError::Other)?;
        let status = response.status;
        if REDIRECT_STATUSES.contains(&status) {
            return Err(RequestError::Other(format!(
                "{method} {} redirected (HTTP {status}); redirects are not followed",
                without_query(&url)
            )));
        }
        if !is_ok(status) {
            return Err(RequestError::Http(HttpError {
                method,
                status,
                url,
                detail: read_error_detail(response),
            }));
        }
        Ok(response)
    }

    fn read_json(method: &str, url: &str, response: RawResponse) -> Result<Value, String> {
        let mut bytes = Vec::new();
        let mut body = response.body;
        body.read_to_end(&mut bytes)
            .map_err(|error| format!("{method} {} failed: {error}", without_query(url)))?;
        serde_json::from_slice(&bytes)
            .map_err(|error| format!("Invalid JSON from {}: {error}", without_query(url)))
    }

    fn get_json(&self, path: &str) -> Result<Value, String> {
        let url = self.url(path);
        let response = self.send_checked(Request::get(
            &url,
            Some((&self.email, &self.token)),
            "application/json",
        ))?;
        Self::read_json("GET", &url, response)
    }

    pub fn list_attachments(&self, key: &str) -> Result<Vec<Attachment>, String> {
        check_issue_key(key)?;
        let path = format!("/rest/api/3/issue/{key}?fields=attachment");
        let issue = self.get_json(&path)?;
        match issue
            .get("fields")
            .and_then(|fields| fields.get("attachment"))
        {
            None | Some(Value::Null) => Ok(Vec::new()),
            Some(attachments) => Vec::<Attachment>::deserialize(attachments)
                .map_err(|error| format!("Unexpected attachment list for {key}: {error}")),
        }
    }

    pub fn upload_attachments(
        &self,
        key: &str,
        files: &[UploadFile],
    ) -> Result<Vec<Attachment>, RequestError> {
        check_issue_key(key).map_err(RequestError::Other)?;
        let url = self.url(&format!("/rest/api/3/issue/{key}/attachments"));
        let (content_type, len, reader) =
            multipart::form(files, &multipart::boundary()).map_err(|error| {
                RequestError::Other(format!("POST {} failed: {error}", without_query(&url)))
            })?;
        let response = self.send_checked(Request {
            method: "POST",
            url: &url,
            basic: Some((&self.email, &self.token)),
            accept: "application/json",
            headers: &[
                ("X-Atlassian-Token", "no-check"),
                ("Content-Type", &content_type),
            ],
            body: Some(Body { reader, len }),
        })?;
        let unexpected = || format!("Unexpected upload response from Jira for {key}");
        match Self::read_json("POST", &url, response).map_err(RequestError::Other)? {
            created @ Value::Array(_) => Vec::<Attachment>::deserialize(created)
                .map_err(|_| RequestError::Other(unexpected())),
            _ => Err(RequestError::Other(unexpected())),
        }
    }

    /// Follows redirects by hand: the content URL redirects to a signed media URL on another
    /// host, and the Authorization header must not travel to any origin other than the API base.
    pub fn open_attachment(&self, id: &str) -> Result<Box<dyn Read>, String> {
        check_attachment_id(id)?;
        let mut url = self.url(&format!("/rest/api/3/attachment/content/{id}"));
        let mut basic = Some((self.email.as_str(), self.token.as_str()));
        for _ in 0..=MAX_REDIRECTS {
            let response = self.http.send(Request::get(&url, basic, "*/*"))?;
            if !REDIRECT_STATUSES.contains(&response.status) {
                if !is_ok(response.status) {
                    return Err(HttpError {
                        method: "GET".to_string(),
                        status: response.status,
                        url,
                        detail: None,
                    }
                    .to_string());
                }
                return Ok(response.body);
            }
            let location = response
                .header("location")
                .filter(|location| !location.is_empty())
                .ok_or_else(|| format!("Redirect without Location for attachment {id}"))?;
            let next = resolve(&url, location);
            check_url(&next)?;
            if origin_of(&next) != origin_of(&url) {
                basic = None;
            }
            url = next;
        }
        Err(format!("Too many redirects for attachment {id}"))
    }
}
