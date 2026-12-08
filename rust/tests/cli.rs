use std::fs;

struct Outcome {
    code: i32,
    out: String,
    err: String,
}

fn run(args: &[&str]) -> Outcome {
    let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
    let mut out = Vec::new();
    let mut err = Vec::new();
    let code = jat::run(&args, &mut out, &mut err);
    Outcome {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

fn node_usage() -> String {
    let source = fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../src/cli.ts"))
        .unwrap()
        .replace("\r\n", "\n");
    let start = source.find("const USAGE = `").unwrap() + "const USAGE = `".len();
    let len = source[start..].find("`;").unwrap();
    format!("{}\n", &source[start..start + len])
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
        &["list", "PROJ-1", "--version"],
    ] {
        assert_outcome(args, 0, &version, "");
    }
}

#[test]
fn help_flags_and_no_arguments_print_the_node_usage() {
    let usage = node_usage();
    for args in [&["--help"][..], &["-h"], &[]] {
        assert_outcome(args, 0, &usage, "");
    }
}

#[test]
fn usage_constant_matches_the_node_source() {
    assert_eq!(format!("{}\n", jat::usage::USAGE), node_usage());
}

#[test]
fn unknown_commands_print_the_usage_to_stderr_and_exit_2() {
    let usage = node_usage();
    for args in [&["nope"][..], &["auth"], &["auth", "nope"]] {
        assert_outcome(args, 2, "", &usage);
    }
}

#[test]
fn an_unknown_option_exits_1() {
    let result = run(&["list", "PROJ-1", "--nope"]);
    assert_eq!(result.code, 1);
    assert_eq!(result.out, "");
    assert!(
        result.err.starts_with("jat: Unknown option '--nope'"),
        "{}",
        result.err
    );
}

#[test]
fn parse_errors_match_the_node_messages() {
    let cases: &[(&[&str], &str)] = &[
        (
            &["list", "PROJ-1", "--nope"],
            "jat: Unknown option '--nope'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--nope\"\n",
        ),
        (
            &["-x"],
            "jat: Unknown option '-x'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"-x\"\n",
        ),
        (
            &["-hx"],
            "jat: Unknown option '-x'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"-x\"\n",
        ),
        (
            &["--nope=1"],
            "jat: Unknown option '--nope'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--nope\"\n",
        ),
        (
            &["list", "--json=yes"],
            "jat: Option '--json' does not take an argument\n",
        ),
        (
            &["--version=1"],
            "jat: Option '-V, --version' does not take an argument\n",
        ),
        (
            &["get", "PROJ-1", "--out"],
            "jat: Option '--out <value>' argument missing\n",
        ),
        (
            &["get", "PROJ-1", "--out", "--json"],
            "jat: Option '--out' argument is ambiguous.\nDid you forget to specify the option argument for '--out'?\nTo specify an option argument starting with a dash use '--out=-XYZ'.\n",
        ),
        (
            &["--=x"],
            "jat: Unknown option '--=x'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--=x\"\n",
        ),
        (
            &["--=a=b"],
            "jat: Unknown option '--'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--\"\n",
        ),
        (
            &["--=="],
            "jat: Unknown option '--'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--\"\n",
        ),
        (
            &["--a\"b\t"],
            "jat: Unknown option '--a\"b\t'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--a\\\"b\\t\"\n",
        ),
        (
            &["--version", "--nope"],
            "jat: Unknown option '--nope'. To specify a positional argument starting with a '-', place it at the end of the command after '--', as in '-- \"--nope\"\n",
        ),
    ];
    for &(args, err) in cases {
        assert_outcome(args, 1, "", err);
    }
}

#[test]
fn values_and_positionals_follow_node_parse_args() {
    let not_available = "jat: 'get' is not available in the Rust build yet\n";
    for args in [
        &["get", "PROJ-1", "--out=-dir"][..],
        &["get", "PROJ-1", "--out="],
        &["get", "PROJ-1", "--out", "-"],
        &["get", "--", "--version"],
        &["get", "-"],
    ] {
        assert_outcome(args, 1, "", not_available);
    }
    let version = format!("{}\n", env!("CARGO_PKG_VERSION"));
    assert_outcome(&["-hV"], 0, &version, "");
}

#[test]
fn commands_not_ported_yet_exit_1_with_one_line() {
    let cases: [(&[&str], &str); 6] = [
        (
            &[
                "auth",
                "login",
                "--site",
                "acme.atlassian.net",
                "--email",
                "me@example.com",
            ],
            "auth login",
        ),
        (&["auth", "status"], "auth status"),
        (&["auth", "logout"], "auth logout"),
        (&["list", "PROJ-1", "--json"], "list"),
        (&["get", "PROJ-1", "--out", "dir", "--max-size", "5"], "get"),
        (&["upload", "PROJ-1", "a.txt", "b.txt"], "upload"),
    ];
    for (args, command) in cases {
        let err = format!("jat: '{command}' is not available in the Rust build yet\n");
        assert_outcome(args, 1, "", &err);
    }
}
