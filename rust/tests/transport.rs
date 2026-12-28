use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fs;
use std::io::{self, Read};
use std::time::Duration;

use jira::api::attachments::AttachmentClient;
use jira::api::request::{ApiRequest, Method};
use jira::api::site::cloud_id;
use jira::api::transport::Transport;
use jira::ctx::{Http, RawResponse, Request, SendError, SendErrorKind};
use jira::upload::UploadFile;
use serde_json::{Value, json};

const API: &str = "https://acme.atlassian.net";
const MAY_HAVE_APPLIED: &str = "; the change may have been applied; check first";

type Reply = Result<(u16, Vec<(&'static str, &'static str)>, &'static str), SendErrorKind>;

/// Answers in order and records every request.
struct Script {
    replies: RefCell<VecDeque<Reply>>,
    sent: RefCell<Vec<String>>,
}

impl Script {
    fn new(replies: impl IntoIterator<Item = Reply>) -> Self {
        Self {
            replies: RefCell::new(replies.into_iter().collect()),
            sent: RefCell::default(),
        }
    }

    fn count(&self) -> usize {
        self.sent.borrow().len()
    }
}

impl Http for Script {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        self.sent
            .borrow_mut()
            .push(format!("{} {}", request.method, request.url));
        if let Some(mut body) = request.body {
            io::copy(&mut body.reader, &mut io::sink()).unwrap();
        }
        let reply = self.replies.borrow_mut().pop_front().expect("one reply");
        let (status, headers, body) = reply.map_err(|kind| SendError {
            kind,
            message: "lost".to_string(),
        })?;
        Ok(RawResponse {
            status,
            headers: headers
                .into_iter()
                .map(|(name, value)| (name.to_string(), value.to_string()))
                .collect(),
            body: Box::new(body.as_bytes()),
        })
    }
}

const ISSUE: Reply = Ok((200, Vec::new(), r#"{"fields":{"attachment":[]}}"#));

fn status(status: u16, retry_after: Option<&'static str>) -> Reply {
    let headers = retry_after
        .map(|seconds| ("Retry-After", seconds))
        .into_iter()
        .collect();
    Ok((status, headers, ""))
}

/// Lists the attachments and returns the result with the delays that were asked for.
fn list(http: &Script) -> (Result<usize, String>, Vec<u64>) {
    let slept = RefCell::new(Vec::new());
    let sleep = |delay: Duration| slept.borrow_mut().push(delay.as_secs());
    let result = AttachmentClient::new(http, API, "me@x.io", "SECRET")
        .unwrap()
        .with_sleep(&sleep)
        .list_attachments("PROJ-1")
        .map(|attachments| attachments.len());
    (result, slept.into_inner())
}

#[test]
fn a_read_is_sent_again_after_a_network_error() {
    for kind in [
        SendErrorKind::NotSent,
        SendErrorKind::Interrupted,
        SendErrorKind::TimedOut,
    ] {
        let http = Script::new([Err(kind), ISSUE]);
        assert_eq!(list(&http), (Ok(0), Vec::new()), "{kind:?}");
        assert_eq!(http.count(), 2);
    }
}

#[test]
fn a_refused_request_and_other_statuses_are_not_sent_again() {
    for reply in [Err(SendErrorKind::Refused), status(500, None)] {
        let http = Script::new([reply]);
        assert!(list(&http).0.is_err());
        assert_eq!(http.count(), 1);
    }
}

#[test]
fn a_busy_server_is_given_the_time_it_asks_for_up_to_ten_seconds() {
    for (code, retry_after, seconds) in [
        (429, Some("3"), 3),
        (503, Some("120"), 10),
        (503, None, 1),
        (429, Some("Wed, 21 Oct 2026 07:28:00 GMT"), 1),
    ] {
        let http = Script::new([status(code, retry_after), ISSUE]);
        assert_eq!(
            list(&http),
            (Ok(0), vec![seconds]),
            "{code} {retry_after:?}"
        );
    }
}

#[test]
fn a_read_is_sent_twice_at_most() {
    let http = Script::new([status(429, None), status(429, None)]);
    let (result, slept) = list(&http);
    assert_eq!(
        result,
        Err(format!("GET {API}/rest/api/3/issue/PROJ-1 -> HTTP 429"))
    );
    assert_eq!((http.count(), slept), (2, vec![1]));
}

fn upload(http: &Script) -> String {
    let path = std::env::temp_dir().join(format!(
        "jira-transport-{}-{:p}.log",
        std::process::id(),
        http
    ));
    fs::write(&path, "abc").unwrap();
    let files = [UploadFile {
        path: path.clone(),
        name: "a.log".to_string(),
        size: 3,
    }];
    let result = AttachmentClient::new(http, API, "me@x.io", "SECRET")
        .unwrap()
        .upload_attachments("PROJ-1", &files);
    let _ = fs::remove_file(path);
    result.unwrap_err().to_string()
}

#[test]
fn a_lost_write_is_not_sent_again_and_says_it_may_have_been_applied() {
    for kind in [SendErrorKind::Interrupted, SendErrorKind::TimedOut] {
        let http = Script::new([Err(kind)]);
        assert_eq!(upload(&http), format!("lost{MAY_HAVE_APPLIED}"), "{kind:?}");
        assert_eq!(http.count(), 1);
    }
}

#[test]
fn a_write_that_never_left_or_was_answered_is_not_in_doubt() {
    for reply in [Err(SendErrorKind::NotSent), status(503, Some("1"))] {
        let http = Script::new([reply]);
        assert!(!upload(&http).contains(MAY_HAVE_APPLIED));
        assert_eq!(http.count(), 1);
    }
}

#[test]
fn a_download_retries_the_whole_redirect_chain() {
    let media = "https://api.media.atlassian.com/file";
    let redirect = || Ok((302, vec![("Location", media)], ""));
    let http = Script::new([
        redirect(),
        status(503, None),
        redirect(),
        Ok((200, Vec::new(), "bytes")),
    ]);
    let sleep = |_: Duration| {};
    let mut content = String::new();
    AttachmentClient::new(&http, API, "me@x.io", "SECRET")
        .unwrap()
        .with_sleep(&sleep)
        .open_attachment("7")
        .unwrap()
        .read_to_string(&mut content)
        .unwrap();
    assert_eq!(content, "bytes");
    let first = format!("GET {API}/rest/api/3/attachment/content/7");
    let second = format!("GET {media}");
    assert_eq!(
        *http.sent.borrow(),
        [first.clone(), second.clone(), first, second]
    );
}

/// Sends the request through a transport that does not wait between tries.
fn send(http: &Script, request: &ApiRequest) -> Result<Value, String> {
    Transport::new(http, API, "me@x.io", "SECRET")
        .unwrap()
        .with_sleep(&|_| {})
        .send(request)
        .map_err(|error| error.to_string())
}

#[test]
fn the_target_encodes_the_query_values() {
    let request = ApiRequest::get("/rest/api/3/user/search")
        .with("query", "a b&c")
        .with("maxResults", "5");
    assert_eq!(
        request.target(),
        "/rest/api/3/user/search?query=a%20b%26c&maxResults=5"
    );
}

#[test]
fn a_read_post_is_retried_and_an_empty_answer_is_null() {
    let http = Script::new([status(503, None), status(204, None)]);
    let request = ApiRequest::read_post("/rest/api/3/search/jql", json!({"jql": "x"}));
    assert_eq!(send(&http, &request), Ok(Value::Null));
    let sent = format!("POST {API}/rest/api/3/search/jql");
    assert_eq!(*http.sent.borrow(), [sent.clone(), sent]);
}

#[test]
fn a_write_request_is_sent_once() {
    for reply in [Err(SendErrorKind::TimedOut), status(429, None)] {
        let http = Script::new([reply]);
        let request = ApiRequest::write(Method::Put, "/rest/api/3/issue/PROJ-1", json!({}));
        assert!(send(&http, &request).is_err());
        assert_eq!(http.count(), 1);
    }
}

#[test]
fn a_jira_error_names_the_request_without_its_query() {
    let http = Script::new([Ok((
        400,
        vec![("Content-Type", "application/json")],
        r#"{"errorMessages":["bad field"]}"#,
    ))]);
    let request = ApiRequest::get("/rest/api/3/issue/PROJ-1").with("fields", "secret");
    assert_eq!(
        send(&http, &request),
        Err(format!(
            "GET {API}/rest/api/3/issue/PROJ-1 -> HTTP 400: bad field"
        ))
    );
}

struct Reset;

impl Read for Reset {
    fn read(&mut self, _buffer: &mut [u8]) -> io::Result<usize> {
        Err(io::ErrorKind::ConnectionReset.into())
    }
}

/// Answers 200 and loses the connection in the middle of the first body.
struct LostBody {
    sent: Cell<usize>,
    body: &'static str,
}

impl LostBody {
    fn new(body: &'static str) -> Self {
        Self {
            sent: Cell::new(0),
            body,
        }
    }
}

impl Http for LostBody {
    fn send(&self, _request: Request) -> Result<RawResponse, SendError> {
        self.sent.set(self.sent.get() + 1);
        let body: Box<dyn Read> = if self.sent.get() == 1 {
            Box::new(Reset)
        } else {
            Box::new(self.body.as_bytes())
        };
        Ok(RawResponse {
            status: 200,
            headers: Vec::new(),
            body,
        })
    }
}

#[test]
fn a_read_that_loses_its_body_is_sent_again() {
    let http = LostBody::new(r#"{"a":1}"#);
    let answer = Transport::new(&http, API, "me@x.io", "SECRET")
        .unwrap()
        .send(&ApiRequest::get("/rest/api/3/myself"))
        .map_err(|error| error.to_string());
    assert_eq!(answer, Ok(json!({"a": 1})));
    assert_eq!(http.sent.get(), 2);
}

#[test]
fn the_cloud_id_is_asked_again_when_its_body_is_lost() {
    let http = LostBody::new(r#"{"cloudId":"c-1"}"#);
    let id = cloud_id(&http, "acme.atlassian.net", &|_| {});
    assert_eq!(id, Ok("c-1".to_string()));
    assert_eq!(http.sent.get(), 2);
}

#[test]
fn a_write_that_loses_its_body_is_not_sent_again() {
    let http = LostBody::new("{}");
    let request = ApiRequest::write(Method::Put, "/rest/api/3/issue/PROJ-1", json!({}));
    let error = Transport::new(&http, API, "me@x.io", "SECRET")
        .unwrap()
        .send(&request)
        .unwrap_err()
        .to_string();
    assert!(error.ends_with(MAY_HAVE_APPLIED), "{error}");
    assert_eq!(http.sent.get(), 1);
}

#[test]
fn a_write_answered_with_no_json_may_have_been_applied() {
    let page = || Ok((200, Vec::new(), "<html>"));
    let write = ApiRequest::write(Method::Post, "/rest/api/3/issue/PROJ-1/comment", json!({}));
    let error = send(&Script::new([page()]), &write).unwrap_err();
    assert!(error.starts_with("Invalid JSON from "), "{error}");
    assert!(error.ends_with(MAY_HAVE_APPLIED), "{error}");
    assert!(upload(&Script::new([page()])).ends_with(MAY_HAVE_APPLIED));
    let read = ApiRequest::get("/rest/api/3/myself");
    let error = send(&Script::new([page()]), &read).unwrap_err();
    assert!(!error.contains(MAY_HAVE_APPLIED), "{error}");
}
