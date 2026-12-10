mod args;
mod package;
mod release_guard;
mod version_check;
#[cfg(test)]
mod workflows;

use std::process::ExitCode;

fn main() -> ExitCode {
    let argv: Vec<String> = std::env::args().skip(1).collect();
    match argv.first().map(String::as_str) {
        Some("version-check") => version_check::run(&argv[1..]),
        Some("release-guard") => release_guard::run(&argv[1..]),
        Some("package") => package::run(&argv[1..]),
        other => {
            eprintln!(
                "[ERROR] unknown xtask command {:?}; expected: version-check, release-guard, package",
                other.unwrap_or("")
            );
            ExitCode::from(2)
        }
    }
}
