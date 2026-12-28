use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use jira::api::attachments::{Attachment, AttachmentClient};
use jira::api::error::{RequestError, read_error_detail};
use jira::api::keys::{check_attachment_id, check_issue_key};
use jira::ctx::{Http, RawResponse, Request, SendError};
use jira::upload::UploadFile;

const API: &str = "https://acme.atlassian.net";
const MEDIA: &str = "https://api.media.atlassian.com";

#[derive(Debug, Clone, PartialEq, Eq)]
struct Sent {
    method: String,
    url: String,
    basic: Option<(String, String)>,
    accept: String,
}

#[derive(Clone)]
struct Reply {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

#[derive(Default)]
struct FakeHttp {
    replies: HashMap<String, Result<Reply, String>>,
    sent: RefCell<Vec<Sent>>,
    bodies: RefCell<Vec<SentBody>>,
}

const KEPT_BODY_BYTES: u64 = 64 * 1024;

/// Counts every byte but keeps only the start, so a huge body is never held in memory.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SentBody {
    headers: Vec<(String, String)>,
    declared_len: u64,
    read_len: u64,
    start: String,
}

impl FakeHttp {
    fn reply(mut self, url: &str, status: u16, headers: &[(&str, &str)], body: &str) -> Self {
        let headers = headers
            .iter()
            .map(|(name, value)| (name.to_string(), value.to_string()))
            .collect();
        self.replies.insert(
            url.to_string(),
            Ok(Reply {
                status,
                headers,
                body: body.to_string(),
            }),
        );
        self
    }

    fn redirect(self, url: &str, location: &str) -> Self {
        self.reply(url, 302, &[("Location", location)], "")
    }

    fn fail(mut self, url: &str, message: &str) -> Self {
        self.replies
            .insert(url.to_string(), Err(message.to_string()));
        self
    }

    fn sent(&self) -> Vec<Sent> {
        self.sent.borrow().clone()
    }
}

impl Http for FakeHttp {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        self.sent.borrow_mut().push(Sent {
            method: request.method.to_string(),
            url: request.url.to_string(),
            basic: request
                .basic
                .map(|(user, pass)| (user.to_string(), pass.to_string())),
            accept: request.accept.to_string(),
        });
        if let Some(mut body) = request.body {
            let mut start = Vec::new();
            (&mut body.reader)
                .take(KEPT_BODY_BYTES)
                .read_to_end(&mut start)
                .unwrap();
            let rest = io::copy(&mut body.reader, &mut io::sink()).unwrap();
            self.bodies.borrow_mut().push(SentBody {
                headers: request
                    .headers
                    .iter()
                    .map(|(name, value)| (name.to_string(), value.to_string()))
                    .collect(),
                declared_len: body.len,
                read_len: start.len() as u64 + rest,
                start: String::from_utf8_lossy(&start).into_owned(),
            });
        }
        let reply = self
            .replies
            .get(request.url)
            .cloned()
            .unwrap_or_else(|| Err(format!("unexpected {}", request.url)))?;
        Ok(RawResponse {
            status: reply.status,
            headers: reply.headers,
            body: Box::new(io::Cursor::new(reply.body.into_bytes())),
        })
    }
}

fn client(http: &FakeHttp) -> AttachmentClient<'_> {
    AttachmentClient::new(http, &format!("{API}/"), "me@x.io", "SECRET").unwrap()
}

fn content(id: &str) -> String {
    format!("{API}/rest/api/3/attachment/content/{id}")
}

fn body_of(reader: Result<Box<dyn Read>, String>) -> String {
    let mut text = String::new();
    reader.unwrap().read_to_string(&mut text).unwrap();
    text
}

fn auth() -> Option<(String, String)> {
    Some(("me@x.io".to_string(), "SECRET".to_string()))
}

#[test]
fn lists_attachments_with_string_ids_in_the_node_json_shape() {
    let http = FakeHttp::default().reply(
        &format!("{API}/rest/api/3/issue/PROJ-1?fields=attachment"),
        200,
        &[("content-type", "application/json")],
        r#"{"fields":{"attachment":[
            {"created":"2024-01-01","mimeType":"text/plain","size":7,"filename":"log.txt","id":1},
            {"id":"2","filename":"b.bin","size":1048576}
        ]}}"#,
    );
    let attachments = client(&http).list_attachments("PROJ-1").unwrap();
    assert_eq!(attachments[0].id, "1");
    assert_eq!(attachments[0].filename_text(), "log.txt");
    assert_eq!(attachments[0].size_bytes(), 7.0);
    assert_eq!(attachments[0].mime_type_text(), "text/plain");
    assert_eq!(
        serde_json::to_string(&attachments).unwrap(),
        r#"[{"id":"1","filename":"log.txt","size":7,"mimeType":"text/plain","created":"2024-01-01"},{"id":"2","filename":"b.bin","size":1048576}]"#
    );
    assert_eq!(
        http.sent(),
        vec![Sent {
            method: "GET".to_string(),
            url: format!("{API}/rest/api/3/issue/PROJ-1?fields=attachment"),
            basic: auth(),
            accept: "application/json".to_string(),
        }]
    );
}

#[test]
fn an_issue_without_attachments_lists_nothing() {
    let url = format!("{API}/rest/api/3/issue/PROJ-1?fields=attachment");
    let http = FakeHttp::default().reply(&url, 200, &[], r#"{"fields":{}}"#);
    assert!(client(&http).list_attachments("PROJ-1").unwrap().is_empty());
}

#[test]
fn missing_size_is_not_finite_and_null_mime_type_is_kept() {
    let url = format!("{API}/rest/api/3/issue/PROJ-1?fields=attachment");
    let http = FakeHttp::default().reply(
        &url,
        200,
        &[],
        r#"{"fields":{"attachment":[{"id":3,"filename":"x","mimeType":null}]}}"#,
    );
    let attachments = client(&http).list_attachments("PROJ-1").unwrap();
    assert!(attachments[0].size_bytes().is_nan());
    assert_eq!(attachments[0].mime_type_text(), "");
    assert_eq!(
        serde_json::to_string(&attachments).unwrap(),
        r#"[{"id":"3","filename":"x","mimeType":null}]"#
    );
}

#[test]
fn rejects_malformed_keys_and_ids_before_any_request() {
    let http = FakeHttp::default();
    assert_eq!(
        client(&http).list_attachments("PROJ-1/../x").err(),
        Some("Invalid Jira key: PROJ-1/../x".to_string())
    );
    assert_eq!(
        client(&http).open_attachment("1?x=y").err(),
        Some("Invalid attachment id: 1?x=y".to_string())
    );
    assert!(http.sent().is_empty());
}

#[test]
fn issue_keys_and_ids_follow_the_node_patterns() {
    for key in ["PROJ-1", "AB_9-42", "A1-0"] {
        assert_eq!(check_issue_key(key), Ok(()), "{key}");
    }
    for key in [
        "A-1", "proj-1", "PROJ-", "PROJ-1a", "1PROJ-1", "PROJ-1-2", "PRÖJ-1", "PROJ-١",
    ] {
        assert_eq!(
            check_issue_key(key),
            Err(format!("Invalid Jira key: {key}")),
            "{key}"
        );
    }
    assert_eq!(check_attachment_id("10001"), Ok(()));
    for id in ["", "1a", "-1", "١"] {
        assert!(check_attachment_id(id).is_err(), "{id}");
    }
}

#[test]
fn sends_auth_to_the_api_but_not_to_the_cross_origin_media_host() {
    let http = FakeHttp::default()
        .redirect(&content("1"), &format!("{MEDIA}/file/1?token=SIGNED"))
        .reply(&format!("{MEDIA}/file/1?token=SIGNED"), 200, &[], "payload");
    assert_eq!(body_of(client(&http).open_attachment("1")), "payload");
    let sent = http.sent();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0].basic, auth());
    assert_eq!(sent[0].accept, "*/*");
    assert_eq!(sent[1].basic, None);
    assert_eq!(sent[1].accept, "*/*");
}

#[test]
fn auth_is_never_sent_again_after_leaving_the_api_origin() {
    let http = FakeHttp::default()
        .redirect(&content("1"), &format!("{API}/same-origin"))
        .redirect(&format!("{API}/same-origin"), &format!("{MEDIA}/hop"))
        .redirect(&format!("{MEDIA}/hop"), &format!("{API}/back"))
        .reply(&format!("{API}/back"), 200, &[], "ok");
    assert_eq!(body_of(client(&http).open_attachment("1")), "ok");
    let basics: Vec<bool> = http.sent().iter().map(|s| s.basic.is_some()).collect();
    assert_eq!(basics, [true, true, false, false]);
}

#[test]
fn follows_every_redirect_status_and_resolves_relative_locations() {
    for status in [301, 302, 303, 307, 308] {
        let http = FakeHttp::default()
            .reply(&content("7"), status, &[("location", "/media/7?sig=1")], "")
            .reply(&format!("{API}/media/7?sig=1"), 200, &[], "seven");
        assert_eq!(
            body_of(client(&http).open_attachment("7")),
            "seven",
            "{status}"
        );
    }
}

#[test]
fn resolves_dot_segments_in_locations_like_new_url() {
    let http = FakeHttp::default()
        .redirect(&content("8"), "../../media/./8/../9?sig=1")
        .reply(&format!("{API}/rest/api/3/media/9?sig=1"), 200, &[], "nine");
    assert_eq!(body_of(client(&http).open_attachment("8")), "nine");
    let http = FakeHttp::default()
        .redirect(&content("6"), "/../../a/./b/..")
        .reply(&format!("{API}/a/"), 200, &[], "six");
    assert_eq!(body_of(client(&http).open_attachment("6")), "six");
}

#[test]
fn refuses_redirects_to_hosts_outside_the_allowlist() {
    let http = FakeHttp::default().redirect(&content("2"), "https://evil.example.com/steal");
    assert_eq!(
        client(&http).open_attachment("2").err(),
        Some("Refusing host outside allowlist: evil.example.com".to_string())
    );
    let http = FakeHttp::default().redirect(&content("2"), "http://api.media.atlassian.com/x");
    assert_eq!(
        client(&http).open_attachment("2").err(),
        Some("Refusing non-HTTPS URL: http://api.media.atlassian.com".to_string())
    );
    assert_eq!(http.sent().len(), 1);
}

#[test]
fn stops_redirect_loops() {
    let http = FakeHttp::default().redirect(&content("3"), "/rest/api/3/attachment/content/3");
    assert_eq!(
        client(&http).open_attachment("3").err(),
        Some("Too many redirects for attachment 3".to_string())
    );
    assert_eq!(http.sent().len(), 6);
}

#[test]
fn fails_clearly_on_a_redirect_without_location() {
    let http = FakeHttp::default().reply(&content("5"), 302, &[], "");
    assert_eq!(
        client(&http).open_attachment("5").err(),
        Some("Redirect without Location for attachment 5".to_string())
    );
}

#[test]
fn errors_never_leak_the_signed_query_string() {
    let http = FakeHttp::default()
        .redirect(&content("4"), &format!("{MEDIA}/missing?token=SIGNED"))
        .reply(
            &format!("{MEDIA}/missing?token=SIGNED"),
            404,
            &[("content-type", "application/json")],
            r#"{"message":"SIGNED"}"#,
        );
    assert_eq!(
        client(&http).open_attachment("4").err(),
        Some(format!("GET {MEDIA}/missing -> HTTP 404"))
    );
}

#[test]
fn transport_errors_pass_through() {
    let http = FakeHttp::default().fail(&content("6"), "GET x failed: reset");
    assert_eq!(
        client(&http).open_attachment("6").err(),
        Some("GET x failed: reset".to_string())
    );
}

#[test]
fn refuses_plain_http_and_hosts_outside_the_allowlist_for_the_api_base() {
    let http = FakeHttp::default();
    assert_eq!(
        AttachmentClient::new(&http, "http://your-site.atlassian.net", "a", "b").err(),
        Some("Refusing non-HTTPS URL: http://your-site.atlassian.net".to_string())
    );
    assert_eq!(
        AttachmentClient::new(&http, "https://evil.example.com", "a", "b").err(),
        Some("Refusing host outside allowlist: evil.example.com".to_string())
    );
}

#[test]
fn reports_401_without_exposing_credentials() {
    let http = FakeHttp::default().reply(
        &format!("{API}/rest/api/3/issue/PROJ-2?fields=attachment"),
        401,
        &[],
        "",
    );
    let message = client(&http).list_attachments("PROJ-2").unwrap_err();
    assert_eq!(
        message,
        format!("GET {API}/rest/api/3/issue/PROJ-2 -> HTTP 401")
    );
    assert!(!message.contains("SECRET") && !message.contains("bWVA"));
}

#[test]
fn http_errors_carry_the_message_jira_sent_back() {
    let http = FakeHttp::default().reply(
        &format!("{API}/rest/api/3/issue/PROJ-3?fields=attachment"),
        401,
        &[("Content-Type", "application/json;charset=UTF-8")],
        r#"{"code":401,"message":"Unauthorized; scope does not match"}"#,
    );
    assert_eq!(
        client(&http).list_attachments("PROJ-3").err(),
        Some(format!(
            "GET {API}/rest/api/3/issue/PROJ-3 -> HTTP 401: Unauthorized; scope does not match"
        ))
    );
}

fn json_response(body: &str) -> RawResponse {
    RawResponse {
        status: 401,
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body: Box::new(io::Cursor::new(body.as_bytes().to_vec())),
    }
}

#[test]
fn detail_reads_the_gateway_message() {
    assert_eq!(
        read_error_detail(json_response(
            r#"{"code":401,"message":"Unauthorized; scope does not match"}"#
        )),
        Some("Unauthorized; scope does not match".to_string())
    );
}

#[test]
fn detail_joins_error_messages_and_field_errors_in_javascript_order() {
    assert_eq!(
        read_error_detail(json_response(
            r#"{"errorMessages":["Issue does not exist."],"errors":{"file":"Too big"}}"#
        )),
        Some("Issue does not exist.; Too big".to_string())
    );
    assert_eq!(
        read_error_detail(json_response(
            r#"{"errors":{"z":"Z","b":"B","10":"ten","2":"two","a":"A","b":"B2"},"message":"M"}"#
        )),
        Some("M; two; ten; Z; B2; A".to_string())
    );
    assert_eq!(
        read_error_detail(json_response(r#"{"errors":["x",1,"y"]}"#)),
        Some("x; y".to_string())
    );
}

#[test]
fn detail_ignores_bodies_that_are_not_json() {
    let html = RawResponse {
        status: 401,
        headers: vec![("content-type".to_string(), "text/html".to_string())],
        body: Box::new(io::Cursor::new(br#"{"message":"x"}"#.to_vec())),
    };
    assert_eq!(read_error_detail(html), None);
    let none = RawResponse {
        status: 401,
        headers: Vec::new(),
        body: Box::new(io::empty()),
    };
    assert_eq!(read_error_detail(none), None);
}

#[test]
fn detail_ignores_malformed_json_empty_bodies_and_bodies_without_messages() {
    for body in [
        r#"{"message":"#,
        "",
        r#"{"message":42,"errorMessages":[null,""]}"#,
        "null",
        "[1]",
    ] {
        assert_eq!(read_error_detail(json_response(body)), None, "{body}");
    }
}

#[test]
fn detail_replaces_control_characters() {
    assert_eq!(
        read_error_detail(json_response(r#"{"message":"bad\u001b[31mred\nline"}"#)),
        Some("bad?[31mred?line".to_string())
    );
}

#[test]
fn detail_is_capped_at_300_characters() {
    let body = format!(r#"{{"message":"{}"}}"#, "é".repeat(5000));
    assert_eq!(
        read_error_detail(json_response(&body)).map(|detail| detail.chars().count()),
        Some(300)
    );
}

struct Endless {
    pulled: std::rc::Rc<RefCell<usize>>,
}

impl Read for Endless {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        *self.pulled.borrow_mut() += 1;
        let chunk = buf.len().min(1024);
        buf[..chunk].fill(b'x');
        Ok(chunk)
    }
}

#[test]
fn detail_stops_reading_a_body_larger_than_the_limit() {
    let pulled = std::rc::Rc::new(RefCell::new(0));
    let response = RawResponse {
        status: 401,
        headers: vec![("content-type".to_string(), "application/json".to_string())],
        body: Box::new(Endless {
            pulled: pulled.clone(),
        }),
    };
    assert_eq!(read_error_detail(response), None);
    assert!(*pulled.borrow() < 64, "pulled {}", pulled.borrow());
}

struct TempDir(PathBuf);

impl TempDir {
    fn new() -> Self {
        static COUNTER: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "jat-jira-client-{}-{}",
            std::process::id(),
            COUNTER.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn file(&self, name: &str, content: &str) -> UploadFile {
        let path = self.0.join(name);
        fs::write(&path, content).unwrap();
        UploadFile {
            path,
            name: name.to_string(),
            size: content.len() as u64,
        }
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn uploads_url(key: &str) -> String {
    format!("{API}/rest/api/3/issue/{key}/attachments")
}

fn upload_error(result: Result<Vec<Attachment>, RequestError>) -> String {
    result.expect_err("expected an error").to_string()
}

#[test]
fn uploads_files_as_one_multipart_post_with_the_no_check_header() {
    let dir = TempDir::new();
    let http = FakeHttp::default().reply(
        &uploads_url("PROJ-1"),
        200,
        &[("content-type", "application/json")],
        r#"[{"id":"20","filename":"crash.log","size":4,"mimeType":"text/plain","created":"now","self":"x"}]"#,
    );
    let created = client(&http)
        .upload_attachments("PROJ-1", &[dir.file("crash.log", "boom")])
        .unwrap();
    assert_eq!(
        serde_json::to_value(&created).unwrap(),
        serde_json::json!([{"id": "20", "filename": "crash.log", "size": 4, "mimeType": "text/plain", "created": "now"}])
    );
    assert_eq!(
        http.sent(),
        vec![Sent {
            method: "POST".to_string(),
            url: uploads_url("PROJ-1"),
            basic: auth(),
            accept: "application/json".to_string(),
        }]
    );
    let bodies = http.bodies.borrow();
    let body = &bodies[0];
    assert_eq!(
        body.headers[0],
        ("X-Atlassian-Token".to_string(), "no-check".to_string())
    );
    let (name, content_type) = &body.headers[1];
    assert_eq!(name, "Content-Type");
    let boundary = content_type
        .strip_prefix("multipart/form-data; boundary=")
        .unwrap();
    assert_eq!(
        body.start,
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"crash.log\"\r\nContent-Type: application/octet-stream\r\n\r\nboom\r\n--{boundary}--\r\n"
        )
    );
    assert_eq!(body.declared_len, body.read_len);
}

#[test]
fn rejects_a_malformed_key_before_uploading() {
    let http = FakeHttp::default();
    assert_eq!(
        upload_error(client(&http).upload_attachments("PROJ-1/../x", &[])),
        "Invalid Jira key: PROJ-1/../x"
    );
    assert!(http.sent().is_empty());
}

#[test]
fn upload_errors_name_the_post_method_and_status() {
    let dir = TempDir::new();
    let http = FakeHttp::default().reply(&uploads_url("PROJ-9"), 401, &[], "");
    let error = client(&http)
        .upload_attachments("PROJ-9", &[dir.file("a", "a")])
        .err()
        .unwrap();
    assert!(matches!(&error, RequestError::Http(http) if http.status == 401));
    assert_eq!(
        error.to_string(),
        format!("POST {} -> HTTP 401", uploads_url("PROJ-9"))
    );
}

#[test]
fn upload_refuses_a_redirect_without_sending_again() {
    let dir = TempDir::new();
    let http = FakeHttp::default().redirect(&uploads_url("PROJ-1"), &format!("{API}/elsewhere"));
    assert_eq!(
        upload_error(client(&http).upload_attachments("PROJ-1", &[dir.file("a", "a")])),
        format!(
            "POST {} redirected (HTTP 302); redirects are not followed",
            uploads_url("PROJ-1")
        )
    );
    assert_eq!(http.sent().len(), 1);
}

#[test]
fn upload_rejects_a_response_that_is_not_a_list() {
    let dir = TempDir::new();
    let http = FakeHttp::default().reply(&uploads_url("PROJ-1"), 200, &[], r#"{"id":"1"}"#);
    assert_eq!(
        upload_error(client(&http).upload_attachments("PROJ-1", &[dir.file("a", "a")])),
        "Unexpected upload response from Jira for PROJ-1"
    );
}

#[test]
fn upload_streams_a_1_gib_sparse_file_with_the_exact_length() {
    let dir = TempDir::new();
    let path = dir.0.join("big.bin");
    let size = 1u64 << 30;
    File::create(&path).unwrap().set_len(size).unwrap();
    let http = FakeHttp::default().reply(&uploads_url("PROJ-1"), 200, &[], "[]");
    let file = UploadFile {
        path,
        name: "big.bin".to_string(),
        size,
    };
    assert!(
        client(&http)
            .upload_attachments("PROJ-1", &[file])
            .unwrap()
            .is_empty()
    );
    let bodies = http.bodies.borrow();
    assert!(bodies[0].declared_len > size);
    assert_eq!(bodies[0].read_len, bodies[0].declared_len);
}
