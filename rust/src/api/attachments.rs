use std::io::Read;
use std::time::Duration;

use serde::de::Deserializer;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::api::error::{HttpError, RequestError};
use crate::api::keys::{check_attachment_id, check_issue_key};
use crate::api::request::ApiRequest;
use crate::api::transport::{Transport, is_ok, read_with_retry};
use crate::ctx::{Body, Http, Request, SendError, SendErrorKind};
use crate::http::{check_url, without_query};
use crate::multipart;
use crate::redirect::{self, RedirectError};
use crate::upload::UploadFile;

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

pub struct AttachmentClient<'a> {
    transport: Transport<'a>,
}

impl<'a> AttachmentClient<'a> {
    pub fn new(
        http: &'a dyn Http,
        api_base: &str,
        email: &str,
        token: &str,
    ) -> Result<Self, String> {
        Ok(Self {
            transport: Transport::new(http, api_base, email, token)?,
        })
    }

    pub fn with_sleep(mut self, sleep: &'a dyn Fn(Duration)) -> Self {
        self.transport = self.transport.with_sleep(sleep);
        self
    }

    pub fn list_attachments(&self, key: &str) -> Result<Vec<Attachment>, String> {
        check_issue_key(key)?;
        let request =
            ApiRequest::get(format!("/rest/api/3/issue/{key}")).with("fields", "attachment");
        let issue = self.transport.get_json(&request)?;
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
        let url = self
            .transport
            .url(&format!("/rest/api/3/issue/{key}/attachments"));
        let (content_type, len, reader) =
            multipart::form(files, &multipart::boundary()).map_err(|error| {
                RequestError::Other(format!("POST {} failed: {error}", without_query(&url)))
            })?;
        let created = self.transport.write_json(Request {
            method: "POST",
            url: &url,
            basic: Some(self.transport.basic()),
            accept: "application/json",
            headers: &[
                ("X-Atlassian-Token", "no-check"),
                ("Content-Type", &content_type),
            ],
            body: Some(Body { reader, len }),
        })?;
        let unexpected = || format!("Unexpected upload response from Jira for {key}");
        match created {
            created @ Value::Array(_) => Vec::<Attachment>::deserialize(created)
                .map_err(|_| RequestError::Other(unexpected())),
            _ => Err(RequestError::Other(unexpected())),
        }
    }

    /// The content URL redirects to a signed media URL on another host, and the Authorization
    /// header must not travel to any origin other than the API base.
    pub fn open_attachment(&self, id: &str) -> Result<Box<dyn Read>, String> {
        check_attachment_id(id)?;
        let url = self
            .transport
            .url(&format!("/rest/api/3/attachment/content/{id}"));
        let refused = |message: String| SendError {
            kind: SendErrorKind::Refused,
            message,
        };
        let mut answered_by = url.clone();
        // One try is the whole redirect chain.
        let response =
            read_with_retry(self.transport.sleep(), || {
                let request = Request::get(&url, Some(self.transport.basic()), "*/*");
                let followed = redirect::follow(self.transport.http(), request, check_url)
                    .map_err(|error| match error {
                        RedirectError::MissingLocation => {
                            refused(format!("Redirect without Location for attachment {id}"))
                        }
                        RedirectError::TooMany => {
                            refused(format!("Too many redirects for attachment {id}"))
                        }
                        RedirectError::Send(error) => error,
                        RedirectError::Other(message) => refused(message),
                    })?;
                answered_by = followed.url;
                Ok(followed.response)
            })
            .map_err(|error| error.message)?;
        if !is_ok(response.status) {
            return Err(HttpError {
                method: "GET".to_string(),
                status: response.status,
                url: answered_by,
                detail: None,
            }
            .to_string());
        }
        Ok(response.body)
    }
}
