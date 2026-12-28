struct Outcome {
    code: i32,
    out: String,
    err: String,
}

fn run(args: &[&str]) -> Outcome {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = jira::run(&args, &mut out, &mut err);
    Outcome {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn usage() -> String {
    format!("{}\n", jira::usage::full(jira::commands::COMMANDS))
}

fn assert_outcome(args: &[&str], code: i32, out: &str, err: &str) {
    let result = run(args);
    assert_eq!(
        (result.code, result.out.as_str(), result.err.as_str()),
        (code, out, err),
        "args: {args:?}"
    );
}

#[test]
fn version_flags_print_the_cargo_version() {
    let version = format!("{}\n", env!("CARGO_PKG_VERSION"));
    for args in [
        &["--version"][..],
        &["-V"],
        &["attachment", "list", "PROJ-1", "--version"],
    ] {
        assert_outcome(args, 0, &version, "");
    }
}

#[test]
fn help_flags_and_no_arguments_print_the_usage() {
    let usage = usage();
    for args in [&["--help"][..], &["-h"], &[]] {
        assert_outcome(args, 0, &usage, "");
    }
}

#[test]
fn unknown_commands_print_the_usage_to_stderr_and_exit_2() {
    let usage = usage();
    for args in [&["nope"][..], &["auth"], &["auth", "nope"]] {
        assert_outcome(args, 2, "", &usage);
    }
}

#[test]
fn an_unknown_option_exits_1() {
    let result = run(&["attachment", "list", "PROJ-1", "--nope"]);
    assert_eq!(result.code, 1);
    assert_eq!(result.out, "");
    assert!(
        result.err.starts_with("jira: Unknown option '--nope'"),
        "{}",
        result.err
    );
}

#[test]
fn update_only_options_are_unknown_for_other_commands() {
    for option in ["--check", "--force"] {
        let result = run(&["attachment", "list", "PROJ-1", option]);
        assert_eq!(result.code, 1);
        assert_eq!(result.out, "");
        assert!(
            result
                .err
                .starts_with(&format!("jira: Unknown option '{option}'")),
            "{}",
            result.err
        );
    }
}

#[test]
fn parse_errors_match_the_node_messages() {
    let cases: &[(&[&str], &str)] = &[
        (
            &["attachment", "list", "PROJ-1", "--nope"],
            "jira: Unknown option '--nope'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--nope\"\n",
        ),
        (
            &["-x"],
            "jira: Unknown option '-x'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"-x\"\n",
        ),
        (
            &["-hx"],
            "jira: Unknown option '-x'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"-x\"\n",
        ),
        (
            &["--nope=1"],
            "jira: Unknown option '--nope'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--nope\"\n",
        ),
        (
            &["attachment", "list", "--json=yes"],
            "jira: Option '--json' does not take an argument\n",
        ),
        (
            &["--version=1"],
            "jira: Option '-V, --version' does not take an argument\n",
        ),
        (
            &["attachment", "get", "PROJ-1", "--out"],
            "jira: Option '--out <value>' argument missing\n",
        ),
        (
            &["attachment", "get", "PROJ-1", "--out", "--json"],
            "jira: Option '--out' argument is ambiguous.\nDid you forget to specify the option argument for '--out'?\nTo specify an option argument starting with a dash use '--out=-XYZ'.\n",
        ),
        (
            &["--=x"],
            "jira: Unknown option '--=x'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--=x\"\n",
        ),
        (
            &["--=a=b"],
            "jira: Unknown option '--'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--\"\n",
        ),
        (
            &["--=="],
            "jira: Unknown option '--'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--\"\n",
        ),
        (
            &["--a\"b\t"],
            "jira: Unknown option '--a\"b\t'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--a\\\"b\\t\"\n",
        ),
        (
            &["--version", "--nope"],
            "jira: Unknown option '--nope'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--nope\"\n",
        ),
    ];
    for &(args, err) in cases {
        assert_outcome(args, 1, "", err);
    }
}

#[test]
fn values_and_positionals_follow_node_parse_args() {
    let bad_max_size = "jira: --max-size must be a positive number of MB\n";
    for args in [
        &["attachment", "get", "PROJ-1", "--out=-dir", "--max-size=0"][..],
        &["attachment", "get", "PROJ-1", "--out=", "--max-size=0"],
        &["attachment", "get", "PROJ-1", "--out", "-", "--max-size=0"],
    ] {
        assert_outcome(args, 1, "", bad_max_size);
    }
    assert_outcome(
        &["attachment", "get", "--", "--version"],
        1,
        "",
        "jira: Invalid Jira key: --VERSION\n",
    );
    assert_outcome(
        &["attachment", "get", "-"],
        1,
        "",
        "jira: Invalid Jira key: -\n",
    );
    let version = format!("{}\n", env!("CARGO_PKG_VERSION"));
    assert_outcome(&["-hV"], 0, &version, "");
}
