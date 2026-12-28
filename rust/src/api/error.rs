use std::fmt;
use std::io::Read;

use serde::Deserialize;
use serde::de::{self, Deserializer, IgnoredAny, MapAccess, SeqAccess, Visitor};
use serde_json::Value;

use crate::ctx::RawResponse;
use crate::redirect::{origin_of, path_of};
use crate::safe_name::printable;

const MAX_DETAIL_CHARS: usize = 300;
const MAX_DETAIL_BODY_BYTES: u64 = 16 * 1024;

/// Displays origin and path only, never the query of a signed URL.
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

/// The message fields of a Jira error body.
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
