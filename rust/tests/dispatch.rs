use std::io;

use jira::args::{OptionSpec, ParsedArgs, ROOT, flag};
use jira::commands::{self, Command};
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

fn echo_positionals(args: &ParsedArgs, ctx: &mut Ctx) -> i32 {
    let _ = writeln!(ctx.out, "{}", args.positionals.join(","));
    let _ = writeln!(ctx.err, "json={}", args.has("json"));
    7
}

const TABLE: &[Command] = &[Command {
    path: &["list"],
    options: &[flag("json")],
    run: echo_positionals,
}];

#[test]
fn a_ported_command_runs_its_handler_and_returns_its_exit_code() {
    let argv: Vec<String> = ["list", "PROJ-1", "--json"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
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
    assert_eq!(
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap()
        ),
        (7, "list,PROJ-1\n".to_string(), "json=true\n".to_string())
    );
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
