use std::io::Read;

use serde_json::Value;

use crate::api::error::{HttpError, RequestError, read_error_detail};
use crate::ctx::{Http, RawResponse, Request};
use crate::http::{check_url, without_query};
use crate::redirect::REDIRECT_STATUSES;

pub(crate) fn is_ok(status: u16) -> bool {
    (200..300).contains(&status)
}

pub struct Transport<'a> {
    http: &'a dyn Http,
    api_base: String,
    email: String,
    token: String,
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
        })
    }

    pub(crate) fn http(&self) -> &'a dyn Http {
        self.http
    }

    pub(crate) fn url(&self, path: &str) -> String {
        format!("{}{path}", self.api_base)
    }

    pub(crate) fn basic(&self) -> (&str, &str) {
        (&self.email, &self.token)
    }

    /// Never follows a redirect: Authorization must not leave the API origin.
    pub(crate) fn send_checked(&self, request: Request) -> Result<RawResponse, RequestError> {
        let method = request.method.to_string();
        let url = request.url.to_string();
        let response = self
            .http
            .send(request)
            .map_err(|error| RequestError::Other(error.message))?;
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

    pub(crate) fn get_json(&self, path: &str) -> Result<Value, String> {
        let url = self.url(path);
        let response =
            self.send_checked(Request::get(&url, Some(self.basic()), "application/json"))?;
        read_json("GET", &url, response)
    }
}

pub(crate) fn read_json(method: &str, url: &str, response: RawResponse) -> Result<Value, String> {
    let mut bytes = Vec::new();
    let mut body = response.body;
    body.read_to_end(&mut bytes)
        .map_err(|error| format!("{method} {} failed: {error}", without_query(url)))?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("Invalid JSON from {}: {error}", without_query(url)))
}
