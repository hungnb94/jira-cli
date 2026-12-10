mod args;
mod version_check;

use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match argv.first().map(String::as_str) {
        Some("version-check") => version_check::run(&argv[1..]),
        other => {
            eprintln!(
                "[ERROR] unknown xtask command {:?}; expected: version-check",
                other.unwrap_or("")
            );
            ExitCode::from(2)
        }
    }
}
