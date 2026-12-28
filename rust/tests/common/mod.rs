//! A logged in account and a scripted Jira for the tests of the commands.
#![allow(dead_code)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::fs;
use std::io::{self, Read};
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use jira::ctx::{
    Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner, SendError,
};
use serde_json::Value;

pub const SITE: &str = "acme.atlassian.net";
pub const API: &str = "https://acme.atlassian.net";
pub const EMAIL: &str = "me@example.com";
pub const TOKEN: &str = "secret-token";

/// What one request carried.
#[derive(Debug, Clone, PartialEq)]
pub struct Sent {
    pub method: String,
    pub url: String,
    pub basic: Option<(String, String)>,
    pub body: Option<Value>,
}

struct Jira {
    replies: RefCell<VecDeque<(u16, String)>>,
    sent: RefCell<Vec<Sent>>,
}

impl Http for Jira {
    fn send(&self, request: Request) -> Result<RawResponse, SendError> {
        let body = request.body.map(|mut body| {
            let mut bytes = Vec::new();
            body.reader.read_to_end(&mut bytes).unwrap();
            serde_json::from_slice(&bytes).unwrap()
        });
        self.sent.borrow_mut().push(Sent {
            method: request.method.to_string(),
            url: request.url.to_string(),
            basic: request
                .basic
                .map(|(user, pass)| (user.to_string(), pass.to_string())),
            body,
        });
        let (status, reply) = self
            .replies
            .borrow_mut()
            .pop_front()
            .expect("a reply for every request");
        Ok(RawResponse {
            status,
            headers: vec![("Content-Type".to_string(), "application/json".to_string())],
            body: Box::new(io::Cursor::new(reply.into_bytes())),
        })
    }
}

struct NoRunner;

impl Runner for NoRunner {
    fn run(&self, _invocation: &Invocation) -> io::Result<RunResult> {
        unreachable!("the file store runs no child process")
    }
}

struct ConfigHome(PathBuf);

impl ConfigHome {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let dir = std::env::temp_dir().join(format!(
            "jira-command-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("jira")).unwrap();
        Self(dir)
    }

    fn log_in(&self, api_base: &str) {
        let config = serde_json::json!({
            "site": SITE,
            "email": EMAIL,
            "apiBase": api_base,
            "store": "file",
            "silentRead": true,
        });
        let token = serde_json::json!({"accounts": {EMAIL: TOKEN}});
        fs::write(self.0.join("jira/config.json"), config.to_string()).unwrap();
        fs::write(self.0.join("jira/token.json"), token.to_string()).unwrap();
    }
}

impl Drop for ConfigHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub struct Outcome {
    pub code: i32,
    pub out: String,
    pub err: String,
    pub sent: Vec<Sent>,
}

impl Outcome {
    /// `METHOD url` of every request, in order.
    pub fn requests(&self) -> Vec<String> {
        self.sent
            .iter()
            .map(|sent| format!("{} {}", sent.method, sent.url))
            .collect()
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.out).unwrap()
    }
}

fn invoke(home: &ConfigHome, argv: &[&str], replies: &[(u16, &str)]) -> Outcome {
    let argv: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
    let jira = Jira {
        replies: RefCell::new(
            replies
                .iter()
                .map(|(status, body)| (*status, body.to_string()))
                .collect(),
        ),
        sent: RefCell::default(),
    };
    let dir = home.0.to_string_lossy().into_owned();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::empty();
    let mut ctx = Ctx {
        out: &mut out,
        err: &mut err,
        env: &|name| (name == "XDG_CONFIG_HOME").then(|| dir.clone()),
        input: &mut input,
        stdin_is_tty: false,
        runner: &NoRunner,
        http: &jira,
        platform: Platform::Linux,
    };
    let code = jira::run_with(&argv, &mut ctx);
    Outcome {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
        sent: jira.sent.into_inner(),
    }
}

/// Runs a command logged in to the site itself, answering its requests in order.
pub fn run(argv: &[&str], replies: &[(u16, &str)]) -> Outcome {
    run_against(API, argv, replies)
}

pub fn run_against(api_base: &str, argv: &[&str], replies: &[(u16, &str)]) -> Outcome {
    let home = ConfigHome::new();
    home.log_in(api_base);
    invoke(&home, argv, replies)
}

pub fn run_logged_out(argv: &[&str]) -> Outcome {
    invoke(&ConfigHome::new(), argv, &[])
}
