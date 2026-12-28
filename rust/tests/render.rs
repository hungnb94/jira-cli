use std::io;

use jira::api::request::{ApiRequest, Method};
use jira::args::{self, flag};
use jira::commands::shared::{Performed, perform};
use jira::ctx::{
    Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner, SendError,
};
use jira::render::json_text;
use serde_json::{Value, json};

struct Untouched;

impl Runner for Untouched {
    fn run(&self, _invocation: &Invocation) -> io::Result<RunResult> {
        unreachable!("a dry run must not read the token")
    }
}

impl Http for Untouched {
    fn send(&self, _request: Request) -> Result<RawResponse, SendError> {
        unreachable!("a dry run must not call Jira")
    }
}

#[test]
fn json_text_escapes_the_controls_serde_json_leaves_raw() {
    let value = json!({"name": "a\u{7f}b\u{9b}c\u{1b}é\u{a0}"});
    let text = json_text(&value);
    assert_eq!(
        text,
        "{\n  \"name\": \"a\\u007fb\\u009bc\\u001bé\u{a0}\"\n}"
    );
    assert_eq!(serde_json::from_str::<Value>(&text).unwrap(), value);
}

#[test]
fn a_dry_run_prints_the_request_without_a_login_or_the_network() {
    let argv = ["--dry-run".to_string()];
    let parsed = args::parse(&argv, &[flag("dry-run")]).unwrap();
    let request = ApiRequest::write(Method::Put, "/rest/api/3/issue/PROJ-1", json!({"a": 1}))
        .with("returnIssue", "true");
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::empty();
    let mut ctx = Ctx {
        out: &mut out,
        err: &mut err,
        env: &|name| panic!("a dry run must not look for a config ({name})"),
        input: &mut input,
        stdin_is_tty: false,
        runner: &Untouched,
        http: &Untouched,
        platform: Platform::Linux,
    };
    let performed = perform(&parsed, &mut ctx, &request);
    assert!(matches!(performed, Ok(Performed::DryRun)));
    assert_eq!(
        String::from_utf8(out).unwrap(),
        "PUT /rest/api/3/issue/PROJ-1?returnIssue=true\n{\n  \"a\": 1\n}\n"
    );
    assert!(err.is_empty());
}
