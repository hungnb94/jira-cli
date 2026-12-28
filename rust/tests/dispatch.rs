use std::io;

use jira::args::{OptionSpec, ParsedArgs, ROOT, flag};
use jira::cli_error::CliError;
use jira::commands::{self, Command, LEGACY_SYNTAX_EXIT, SYNTAX_EXIT};
use jira::ctx::{
    Ctx, Http, Invocation, Platform, RawResponse, Request, RunResult, Runner, SendError,
};

struct NoRunner;

impl Runner for NoRunner {
    fn run(&self, _invocation: &Invocation) -> io::Result<RunResult> {
        unreachable!("dispatch must not run child processes")
    }
}

struct NoHttp;

impl Http for NoHttp {
    fn send(&self, _request: Request) -> Result<RawResponse, SendError> {
        unreachable!("dispatch must not call HTTP")
    }
}

fn echo_positionals(args: &ParsedArgs, ctx: &mut Ctx) -> Result<i32, CliError> {
    let _ = writeln!(ctx.out, "{}", args.positionals.join(","));
    let _ = writeln!(ctx.err, "json={}", args.has("json"));
    Ok(7)
}

const TABLE: &[Command] = &[
    Command {
        path: &["list"],
        options: &[flag("json")],
        usage: "jira list <KEY> [--json]",
        max_operands: usize::MAX,
        syntax_exit: LEGACY_SYNTAX_EXIT,
        run: echo_positionals,
    },
    Command {
        path: &["thing", "show"],
        options: &[],
        usage: "jira thing show <ID>",
        max_operands: 1,
        syntax_exit: SYNTAX_EXIT,
        run: echo_positionals,
    },
];

fn dispatch(argv: &[&str]) -> (i32, String, String) {
    let argv: Vec<String> = argv.iter().map(|arg| arg.to_string()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let mut input = io::empty();
    let mut ctx = Ctx {
        out: &mut out,
        err: &mut err,
        env: &|_| None,
        input: &mut input,
        stdin_is_tty: false,
        runner: &NoRunner,
        http: &NoHttp,
        platform: Platform::Linux,
    };
    let code = commands::dispatch(TABLE, &argv, &mut ctx);
    (
        code,
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    )
}

#[test]
fn a_ported_command_runs_its_handler_and_returns_its_exit_code() {
    assert_eq!(
        dispatch(&["list", "PROJ-1", "--json"]),
        (7, "list,PROJ-1\n".to_string(), "json=true\n".to_string())
    );
}

#[test]
fn group_help_lists_the_syntax_of_its_commands() {
    let help = "Usage:\n  jira thing show <ID>\n".to_string();
    assert_eq!(dispatch(&["thing", "--help"]), (0, help, String::new()));
}

#[test]
fn command_help_prints_its_syntax() {
    let help = "Usage: jira thing show <ID>\n".to_string();
    assert_eq!(
        dispatch(&["thing", "show", "--help"]),
        (0, help, String::new())
    );
}

#[test]
fn a_new_command_reports_syntax_errors_with_its_usage_and_exit_2() {
    let (code, out, err) = dispatch(&["thing", "show", "1", "2"]);
    assert_eq!((code, out.as_str()), (2, ""));
    assert_eq!(
        err,
        "jira: Unexpected argument '2'\nusage: jira thing show <ID>\n"
    );
    let (code, _, err) = dispatch(&["thing", "show", "--json"]);
    assert_eq!(code, 2);
    assert!(err.ends_with("\nusage: jira thing show <ID>\n"), "{err}");
}

/// `words` reads every command's options at once, so one name cannot mean two things.
#[test]
fn an_option_name_has_one_kind_across_the_whole_table() {
    let all: Vec<&OptionSpec> = commands::COMMANDS
        .iter()
        .flat_map(|command| command.options)
        .chain(ROOT)
        .collect();
    for option in &all {
        for other in all.iter().filter(|other| other.name == option.name) {
            assert_eq!(
                (option.kind, option.short),
                (other.kind, other.short),
                "--{}",
                option.name
            );
        }
    }
}
