use std::collections::BTreeSet;
use std::io;

use jira::api::request::{ApiRequest, Method};
use jira::args::{self, flag};
use jira::commands::shared::{Performed, perform};
use jira::ctx::{
    Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner, SendError,
};
use jira::render::fields::field_text;
use jira::render::{self, json_text};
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

/// Runs `print` and returns what went to stdout and stderr.
fn printed(print: impl FnOnce(&mut Ctx)) -> (String, String) {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::empty();
    let mut ctx = Ctx {
        out: &mut out,
        err: &mut err,
        env: &|_| None,
        input: &mut input,
        stdin_is_tty: false,
        runner: &Untouched,
        http: &Untouched,
        platform: Platform::Linux,
    };
    print(&mut ctx);
    (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

fn mention_doc() -> Value {
    json!({"type": "doc", "version": 1, "content": [{"type": "paragraph", "content": [
        {"type": "mention", "attrs": {"text": "@An"}},
    ]}]})
}

const WARNING: &str =
    "warning: some content has no Markdown form (mention); use --json --adf before editing it\n";

#[test]
fn text_from_jira_cannot_drive_the_terminal() {
    let (out, _) = printed(|ctx| {
        render::line(ctx, "a\u{1b}[2J\nb");
        render::text(ctx, "c\r\n\td\u{9b}");
        render::row(ctx, &["e\nf\tg".to_string(), "h\u{7}".to_string()]);
    });
    assert_eq!(out, "a?[2J?b\nc\n\td?\ne f g\th?\n");
}

#[test]
fn json_turns_documents_at_any_depth_into_markdown_and_warns_once() {
    let value = json!({"a": [{"body": mention_doc()}], "b": mention_doc()});
    let (out, err) = printed(|ctx| render::json(ctx, &value, false));
    assert_eq!(
        serde_json::from_str::<Value>(&out).unwrap(),
        json!({"a": [{"body": "@An"}], "b": "@An"})
    );
    assert_eq!(err, WARNING);
}

#[test]
fn json_with_adf_keeps_the_documents_and_does_not_warn() {
    let value = json!({"body": mention_doc()});
    let (out, err) = printed(|ctx| render::json(ctx, &value, true));
    assert_eq!(serde_json::from_str::<Value>(&out).unwrap(), value);
    assert!(err.is_empty());
}

#[test]
fn a_field_value_is_shown_by_its_name() {
    let mut notes = BTreeSet::new();
    for (value, text) in [
        (json!(null), "none"),
        (json!("open"), "open"),
        (json!(3), "3"),
        (json!({"displayName": "An", "key": "k"}), "An"),
        (json!({"name": "High", "id": "2"}), "High"),
        (json!({"value": "Red"}), "Red"),
        (json!({"value": "EU", "child": {"value": "FR"}}), "EU > FR"),
        (json!({"key": "PROJ"}), "PROJ"),
        (json!({"id": "2"}), "{\"id\":\"2\"}"),
        (json!([{"name": "a"}, "b"]), "a, b"),
    ] {
        assert_eq!(field_text(&value, &mut notes), text, "{value}");
    }
    assert!(notes.is_empty());
    assert_eq!(field_text(&mention_doc(), &mut notes), "@An");
    assert_eq!(notes, BTreeSet::from(["mention".to_string()]));
}
