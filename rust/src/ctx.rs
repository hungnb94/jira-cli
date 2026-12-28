use std::fmt;
use std::io::{self, BufRead, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<String>,
    pub timeout_ms: Option<u64>,
}

/// `code` is `None` when the child was killed (timeout or signal), like Node's `close` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub trait Runner {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub struct Body {
    pub reader: Box<dyn Read>,
    pub len: u64,
}

pub struct Request<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub basic: Option<(&'a str, &'a str)>,
    pub accept: &'a str,
    pub headers: &'a [(&'a str, &'a str)],
    pub body: Option<Body>,
}

impl<'a> Request<'a> {
    pub fn get(url: &'a str, basic: Option<(&'a str, &'a str)>, accept: &'a str) -> Self {
        Self {
            method: "GET",
            url,
            basic,
            accept,
            headers: &[],
            body: None,
        }
    }
}

/// Redirects come back as plain responses; the caller decides whether to follow them.
pub struct RawResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Box<dyn Read>,
}

impl RawResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }
}

/// Same cap as ureq's `read_to_string`, which `get` used before `send` existed.
pub(crate) const MAX_GET_BODY: u64 = 10 * 1024 * 1024;

/// How far a failed request got, which decides whether it is safe to send again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendErrorKind {
    /// Rejected before any connection: the URL or the request itself is not acceptable.
    Refused,
    NotSent,
    Interrupted,
    TimedOut,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SendError {
    pub kind: SendErrorKind,
    pub message: String,
}

impl fmt::Display for SendError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

/// An error of unknown progress counts as interrupted: the request may have arrived.
impl From<String> for SendError {
    fn from(message: String) -> Self {
        Self {
            kind: SendErrorKind::Interrupted,
            message,
        }
    }
}

pub trait Http {
    fn send(&self, request: Request) -> Result<RawResponse, SendError>;

    fn get(&self, url: &str, basic: Option<(&str, &str)>) -> Result<HttpResponse, String> {
        let response = self
            .send(Request::get(url, basic, "application/json"))
            .map_err(|error| error.message)?;
        read_get(url, response)
    }
}

/// Reads the answer to a `GET` as text; a redirect or an oversized body is an error.
pub(crate) fn read_get(url: &str, response: RawResponse) -> Result<HttpResponse, String> {
    let status = response.status;
    if (300..400).contains(&status) {
        return Err(format!(
            "GET {url} redirected (HTTP {status}); redirects are not followed"
        ));
    }
    let mut bytes = Vec::new();
    response
        .body
        .take(MAX_GET_BODY + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| format!("GET {url} failed: {error}"))?;
    if bytes.len() as u64 > MAX_GET_BODY {
        return Err(format!(
            "GET {url} failed: body exceeds {MAX_GET_BODY} bytes"
        ));
    }
    Ok(HttpResponse {
        status,
        body: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Linux,
    Windows,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

pub struct Ctx<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub input: &'a mut dyn BufRead,
    pub stdin_is_tty: bool,
    pub runner: &'a dyn Runner,
    pub http: &'a dyn Http,
    pub platform: Platform,
}

pub struct ProcessRunner;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// A grandchild can keep the pipes open after the child is killed, so output reads stop here.
const DRAIN_AFTER_KILL: Duration = Duration::from_millis(500);

fn drain(mut source: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = source.read_to_end(&mut bytes);
        let _ = sender.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    receiver
}

fn collect(output: &mpsc::Receiver<String>, killed_at: Option<Instant>) -> String {
    match killed_at {
        None => output.recv().unwrap_or_default(),
        Some(killed_at) => output
            .recv_timeout((killed_at + DRAIN_AFTER_KILL).saturating_duration_since(Instant::now()))
            .unwrap_or_default(),
    }
}

impl Runner for ProcessRunner {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        let mut child = Command::new(&invocation.program)
            .args(&invocation.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Readers start before stdin is written so a child filling its output pipe cannot deadlock us.
        let stdout = drain(child.stdout.take().expect("stdout is piped"));
        let stderr = drain(child.stderr.take().expect("stderr is piped"));
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(invocation.stdin.as_deref().unwrap_or("").as_bytes());
        }
        let deadline = invocation
            .timeout_ms
            .map(|ms| Instant::now() + Duration::from_millis(ms));
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Ok(status);
            }
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                let _ = child.kill();
                let _ = child.wait();
                break Err(Instant::now());
            }
            thread::sleep(POLL_INTERVAL);
        };
        let killed_at = status.err();
        Ok(RunResult {
            code: status.ok().and_then(|status| status.code()),
            stdout: collect(&stdout, killed_at),
            stderr: collect(&stderr, killed_at),
        })
    }
}

#[cfg(test)]
mod http_tests {
    use std::cell::RefCell;

    use super::*;

    type Seen = (String, String, Option<(String, String)>, String);

    struct OneResponse {
        status: u16,
        body: &'static str,
        seen: RefCell<Vec<Seen>>,
    }

    impl Http for OneResponse {
        fn send(&self, request: Request) -> Result<RawResponse, SendError> {
            self.seen.borrow_mut().push((
                request.method.to_string(),
                request.url.to_string(),
                request
                    .basic
                    .map(|(user, pass)| (user.to_string(), pass.to_string())),
                request.accept.to_string(),
            ));
            Ok(RawResponse {
                status: self.status,
                headers: vec![("Content-Type".to_string(), "application/json".to_string())],
                body: Box::new(io::Cursor::new(self.body.as_bytes())),
            })
        }
    }

    fn respond(status: u16, body: &'static str) -> OneResponse {
        OneResponse {
            status,
            body,
            seen: RefCell::default(),
        }
    }

    #[test]
    fn get_sends_a_json_get_and_returns_the_body() {
        let http = respond(404, "{}");
        assert_eq!(
            http.get("https://a.atlassian.net/x", Some(("me", "tok"))),
            Ok(HttpResponse {
                status: 404,
                body: "{}".to_string()
            })
        );
        assert_eq!(
            http.seen.borrow()[0],
            (
                "GET".to_string(),
                "https://a.atlassian.net/x".to_string(),
                Some(("me".to_string(), "tok".to_string())),
                "application/json".to_string()
            )
        );
    }

    #[test]
    fn get_refuses_redirects() {
        assert_eq!(
            respond(302, "").get("https://a.atlassian.net/x", None),
            Err(
                "GET https://a.atlassian.net/x redirected (HTTP 302); redirects are not followed"
                    .to_string()
            )
        );
    }

    #[test]
    fn get_requests_carry_no_extra_headers_and_no_body() {
        let request = Request::get("u", Some(("me", "tok")), "*/*");
        assert_eq!(
            (request.method, request.url, request.basic, request.accept),
            ("GET", "u", Some(("me", "tok")), "*/*")
        );
        assert!(request.headers.is_empty());
        assert!(request.body.is_none());
    }

    #[test]
    fn headers_are_looked_up_without_case() {
        let response = respond(200, "").send(Request::get("u", None, "*/*"));
        let response = response.ok().unwrap();
        assert_eq!(response.header("content-type"), Some("application/json"));
        assert_eq!(response.header("location"), None);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str, stdin: Option<&str>, timeout_ms: Option<u64>) -> RunResult {
        ProcessRunner
            .run(&Invocation {
                program: "/bin/sh".to_string(),
                args: vec!["-c".to_string(), script.to_string()],
                stdin: stdin.map(str::to_string),
                timeout_ms,
            })
            .unwrap()
    }

    #[test]
    fn passes_stdin_and_collects_output_and_exit_code() {
        let result = sh("cat; echo oops >&2; exit 3", Some("hello"), Some(5000));
        assert_eq!(
            result,
            RunResult {
                code: Some(3),
                stdout: "hello".to_string(),
                stderr: "oops\n".to_string()
            }
        );
    }

    #[test]
    fn a_timed_out_child_has_no_exit_code() {
        assert_eq!(sh("exec sleep 5", None, Some(100)).code, None);
    }

    #[test]
    fn a_grandchild_holding_the_pipes_does_not_block_the_timeout() {
        let started = Instant::now();
        assert_eq!(sh("sleep 5 & sleep 5", None, Some(100)).code, None);
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_missing_program_is_not_found() {
        let error = ProcessRunner
            .run(&Invocation {
                program: "/nonexistent/jat-test-binary".to_string(),
                args: Vec::new(),
                stdin: None,
                timeout_ms: None,
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
