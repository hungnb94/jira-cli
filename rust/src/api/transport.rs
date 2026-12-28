use std::io::{Cursor, Read};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::api::error::{HttpError, RequestError, read_error_detail};
use crate::api::request::{Access, ApiRequest};
use crate::ctx::{Body, Http, RawResponse, Request, SendError, SendErrorKind};
use crate::http::{check_url, without_query};
use crate::redirect::REDIRECT_STATUSES;

const RETRY_STATUSES: [u16; 2] = [429, 503];
const DEFAULT_RETRY_SECONDS: u64 = 1;
const MAX_RETRY_SECONDS: u64 = 10;
const MAY_HAVE_APPLIED: &str = "; the change may have been applied; check first";

pub(crate) fn is_ok(status: u16) -> bool {
    (200..300).contains(&status)
}

fn retry_delay(response: &RawResponse) -> Duration {
    let seconds = response
        .header("retry-after")
        .and_then(|value| value.trim().parse().ok())
        .unwrap_or(DEFAULT_RETRY_SECONDS);
    Duration::from_secs(seconds.min(MAX_RETRY_SECONDS))
}

/// Sends a request that changes nothing, a second time when the first try may succeed later.
pub(crate) fn read_with_retry(
    sleep: &dyn Fn(Duration),
    mut attempt: impl FnMut() -> Result<RawResponse, SendError>,
) -> Result<RawResponse, SendError> {
    match attempt() {
        Err(error) if error.kind != SendErrorKind::Refused => attempt(),
        Ok(response) if RETRY_STATUSES.contains(&response.status) => {
            sleep(retry_delay(&response));
            attempt()
        }
        first => first,
    }
}

/// Reads the body as part of the try, so that a connection lost midway counts as a network error.
pub(crate) fn read_within_attempt(
    method: &str,
    url: &str,
    mut response: RawResponse,
) -> Result<RawResponse, SendError> {
    if is_ok(response.status) {
        let mut bytes = Vec::new();
        response.body.read_to_end(&mut bytes).map_err(|error| {
            SendError::from(format!("{method} {} failed: {error}", without_query(url)))
        })?;
        response.body = Box::new(Cursor::new(bytes));
    }
    Ok(response)
}

/// Redirects are errors here: Authorization must not leave the API origin.
fn checked(method: &str, url: &str, response: RawResponse) -> Result<RawResponse, RequestError> {
    let status = response.status;
    if REDIRECT_STATUSES.contains(&status) {
        return Err(RequestError::Other(format!(
            "{method} {} redirected (HTTP {status}); redirects are not followed",
            without_query(url)
        )));
    }
    if !is_ok(status) {
        return Err(RequestError::Http(HttpError {
            method: method.to_string(),
            status,
            url: url.to_string(),
            detail: read_error_detail(response),
        }));
    }
    Ok(response)
}

fn read_body(method: &str, url: &str, response: RawResponse) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    let mut body = response.body;
    body.read_to_end(&mut bytes)
        .map_err(|error| format!("{method} {} failed: {error}", without_query(url)))?;
    Ok(bytes)
}

fn parse_json(url: &str, bytes: &[u8]) -> Result<Value, String> {
    serde_json::from_slice(bytes)
        .map_err(|error| format!("Invalid JSON from {}: {error}", without_query(url)))
}

pub struct Transport<'a> {
    http: &'a dyn Http,
    api_base: String,
    email: String,
    token: String,
    sleep: &'a dyn Fn(Duration),
}

impl<'a> Transport<'a> {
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
            sleep: &thread::sleep,
        })
    }

    pub fn with_sleep(self, sleep: &'a dyn Fn(Duration)) -> Self {
        Self { sleep, ..self }
    }

    pub(crate) fn http(&self) -> &'a dyn Http {
        self.http
    }

    pub(crate) fn sleep(&self) -> &'a dyn Fn(Duration) {
        self.sleep
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.api_base)
    }

    pub(crate) fn basic(&self) -> (&str, &str) {
        (&self.email, &self.token)
    }

    /// An empty answer, as Jira gives to most changes, is `Null`.
    pub fn send(&self, request: &ApiRequest) -> Result<Value, RequestError> {
        let url = self.url(&request.target());
        let bytes = self.exchange(request, &url)?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        parse_json(&url, &bytes).map_err(|error| {
            let note = match request.access {
                Access::Write => MAY_HAVE_APPLIED,
                Access::Read => "",
            };
            RequestError::Other(format!("{error}{note}"))
        })
    }

    /// Like `send`, for a caller that cannot do without an answer.
    pub(crate) fn get_json(&self, request: &ApiRequest) -> Result<Value, RequestError> {
        let url = self.url(&request.target());
        let bytes = self.exchange(request, &url)?;
        parse_json(&url, &bytes).map_err(RequestError::Other)
    }

    fn exchange(&self, request: &ApiRequest, url: &str) -> Result<Vec<u8>, RequestError> {
        let method = request.method.as_str();
        let body = request
            .body
            .as_ref()
            .map(|body| body.to_string().into_bytes());
        let headers: &[(&str, &str)] = if body.is_some() {
            &[("Content-Type", "application/json")]
        } else {
            &[]
        };
        let basic = self.basic();
        // A read may be sent twice, so each try gets a body of its own.
        let build = move || Request {
            method,
            url,
            basic: Some(basic),
            accept: "application/json",
            headers,
            body: body.clone().map(|bytes| Body {
                len: bytes.len() as u64,
                reader: Box::new(Cursor::new(bytes)),
            }),
        };
        match request.access {
            Access::Read => {
                let attempt = || read_within_attempt(method, url, self.http.send(build())?);
                let response = read_with_retry(self.sleep, attempt)
                    .map_err(|error| RequestError::Other(error.message))?;
                let response = checked(method, url, response)?;
                read_body(method, url, response).map_err(RequestError::Other)
            }
            Access::Write => self.write_once(build()),
        }
    }

    pub(crate) fn write_json(&self, request: Request) -> Result<Value, RequestError> {
        let url = request.url.to_string();
        let bytes = self.write_once(request)?;
        parse_json(&url, &bytes)
            .map_err(|error| RequestError::Other(format!("{error}{MAY_HAVE_APPLIED}")))
    }

    /// Sends a change exactly once. When the answer is lost the change may still have been made,
    /// and the error says so.
    fn write_once(&self, request: Request) -> Result<Vec<u8>, RequestError> {
        let method = request.method.to_string();
        let url = request.url.to_string();
        let response = self.http.send(request).map_err(|error| {
            let lost = matches!(
                error.kind,
                SendErrorKind::TimedOut | SendErrorKind::Interrupted
            );
            let note = if lost { MAY_HAVE_APPLIED } else { "" };
            RequestError::Other(format!("{error}{note}"))
        })?;
        let response = checked(&method, &url, response)?;
        read_body(&method, &url, response)
            .map_err(|error| RequestError::Other(format!("{error}{MAY_HAVE_APPLIED}")))
    }
}
