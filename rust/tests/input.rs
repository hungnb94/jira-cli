use std::fs;
use std::io;

use jira::args::{self, ParsedArgs, value};
use jira::cli_error::CliError;
use jira::commands::input::{BODY, body, json_object, limit, start_at, started, visibility};
use jira::ctx::{
    Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner, SendError,
};
use serde_json::{Value, json};

struct Untouched;

impl Runner for Untouched {
    fn run(&self, _invocation: &Invocation) -> io::Result<RunResult> {
        unreachable!("reading input runs no child process")
    }
}

impl Http for Untouched {
    fn send(&self, _request: Request) -> Result<RawResponse, SendError> {
        unreachable!("reading input calls no HTTP")
    }
}

fn parsed(argv: &[&str]) -> ParsedArgs {
    let argv: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
    let mut options = BODY.to_vec();
    options.extend(
        [
            "fields-json",
            "update-json",
            "limit",
            "start-at",
            "visibility",
        ]
        .map(value),
    );
    args::parse(&argv, &options).unwrap()
}

fn with_stdin<T>(stdin: &str, work: impl FnOnce(&mut Ctx) -> T) -> T {
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = stdin.as_bytes();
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
    work(&mut ctx)
}

fn read_body(argv: &[&str], stdin: &str) -> Result<Option<Value>, CliError> {
    with_stdin(stdin, |ctx| body(&parsed(argv), ctx))
}

fn bold_doc() -> Value {
    json!({"type": "doc", "version": 1, "content": [{"type": "paragraph", "content": [
        {"type": "text", "text": "hi", "marks": [{"type": "strong"}]},
    ]}]})
}

fn usage_error<T: std::fmt::Debug>(result: Result<T, CliError>) -> String {
    match result {
        Err(CliError::Usage(message)) => message,
        other => panic!("expected a usage error, got {other:?}"),
    }
}

#[test]
fn a_body_is_markdown_from_a_flag_a_file_or_stdin() {
    let file = std::env::temp_dir().join(format!("jira-input-body-{}", std::process::id()));
    fs::write(&file, "**hi**\n").unwrap();
    let path = file.to_str().unwrap();
    for (argv, stdin) in [
        (&["--body", "**hi**"][..], ""),
        (&["--body-file", path], ""),
        (&["--body-file", "-"], "**hi**\n"),
    ] {
        assert_eq!(read_body(argv, stdin), Ok(Some(bold_doc())), "{argv:?}");
    }
    let _ = fs::remove_file(file);
    assert_eq!(read_body(&[], ""), Ok(None));
}

#[test]
fn an_adf_body_must_be_a_document() {
    let text = bold_doc().to_string();
    assert_eq!(
        read_body(&["--adf", "--body", &text], ""),
        Ok(Some(bold_doc()))
    );
    for text in [
        "hi",
        "{}",
        r#"{"type":"doc","content":[]}"#,
        r#"{"type":"doc","version":1}"#,
    ] {
        assert!(
            matches!(
                read_body(&["--adf", "--body", text], ""),
                Err(CliError::Failed(_))
            ),
            "{text}"
        );
    }
}

#[test]
fn body_and_body_file_exclude_each_other() {
    usage_error(read_body(&["--body", "a", "--body-file", "-"], ""));
}

#[test]
fn a_json_file_holds_an_object_and_keeps_null() {
    let read = |argv: &[&str], stdin: &str| {
        with_stdin(stdin, |ctx| json_object(&parsed(argv), ctx, "fields-json"))
    };
    let object = read(&["--fields-json", "-"], r#"{"duedate":null}"#).unwrap();
    assert_eq!(object.map(Value::Object), Some(json!({"duedate": null})));
    assert_eq!(read(&[], ""), Ok(None));
    for stdin in ["[1]", "nope"] {
        assert!(matches!(
            read(&["--fields-json", "-"], stdin),
            Err(CliError::Failed(_))
        ));
    }
    assert!(matches!(
        read(&["--fields-json", "/nonexistent/jira-fields.json"], ""),
        Err(CliError::Failed(_))
    ));
}

#[test]
fn only_one_option_can_read_stdin() {
    let argv = ["--fields-json", "-", "--update-json", "-"];
    let result = with_stdin("{}", |ctx| json_object(&parsed(&argv), ctx, "fields-json"));
    assert_eq!(usage_error(result), "only one option can read stdin");
}

#[test]
fn limit_and_start_at_have_defaults_and_ranges() {
    assert_eq!(limit(&parsed(&[])), Ok(50));
    assert_eq!(limit(&parsed(&["--limit", "100"])), Ok(100));
    for text in ["0", "101", "ten"] {
        usage_error(limit(&parsed(&["--limit", text])));
    }
    assert_eq!(start_at(&parsed(&[])), Ok(0));
    assert_eq!(start_at(&parsed(&["--start-at", "50"])), Ok(50));
    usage_error(start_at(&parsed(&["--start-at", "x"])));
}

#[test]
fn visibility_names_a_group_or_a_role() {
    assert_eq!(visibility(&parsed(&[])), Ok(None));
    assert_eq!(
        visibility(&parsed(&["--visibility", "role:Dev: core"])),
        Ok(Some(json!({"type": "role", "value": "Dev: core"})))
    );
    for text in ["group:", "user:an", "group"] {
        usage_error(visibility(&parsed(&["--visibility", text])));
    }
}

#[test]
fn started_is_written_the_way_jira_reads_it() {
    for (text, expected) in [
        ("2026-12-28T09:00Z", "2026-12-28T09:00:00.000+0000"),
        ("2026-12-28T09:00+07:00", "2026-12-28T09:00:00.000+0700"),
        ("2026-12-28T09:00:30-0330", "2026-12-28T09:00:30.000-0330"),
        ("2026-12-28T09:00:30.125Z", "2026-12-28T09:00:30.125+0000"),
    ] {
        assert_eq!(started(text), Ok(expected.to_string()), "{text}");
    }
}

#[test]
fn started_needs_a_full_time_with_a_zone() {
    for text in [
        "2026-12-28T09:00",
        "2026-12-28",
        "2026-13-28T09:00Z",
        "2026-12-28T24:00Z",
        "2026-12-28T9:00Z",
        "2026-12-28T09:00+7",
        "2026-12-28T09:00:00.1Z",
        "tomorrow",
    ] {
        usage_error(started(text));
    }
}
