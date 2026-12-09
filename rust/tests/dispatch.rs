use std::io::Write;

use jat::args::{self, ParsedArgs};
use jat::commands::{self, Command};

fn echo_positionals(args: &ParsedArgs, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let _ = writeln!(out, "{}", args.positionals.join(","));
    let _ = writeln!(err, "json={}", args.values.json);
    7
}

const TABLE: &[Command] = &[Command {
    path: &["list"],
    run: Some(echo_positionals),
}];

#[test]
fn a_ported_command_runs_its_handler_and_returns_its_exit_code() {
    let argv: Vec<String> = ["list", "PROJ-1", "--json"]
        .iter()
        .map(|arg| arg.to_string())
        .collect();
    let parsed = args::parse(&argv).unwrap();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = commands::dispatch(TABLE, &parsed, &mut out, &mut err);
    assert_eq!(
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap()
        ),
        (7, "list,PROJ-1\n".to_string(), "json=true\n".to_string())
    );
}
