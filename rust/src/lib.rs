pub mod adf;
pub mod api;
pub mod args;
pub mod cli_error;
pub mod commands;
pub mod config;
pub mod credential_store;
pub mod ctx;
pub mod download;
pub mod format;
pub mod hidden_input;
pub mod http;
pub mod legacy_jat;
pub mod multipart;
pub mod redirect;
pub mod render;
pub mod safe_name;
pub mod update;
pub mod upload;
pub mod usage;

use std::io::{self, IsTerminal, Write};

use ctx::{Ctx, Platform, ProcessRunner};
use http::UreqHttp;

fn process_env(name: &str) -> Option<String> {
    std::env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// Runs with the real process environment, stdin, child processes and platform.
pub fn run(args: &[String], out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    update::install::cleanup_at_startup();
    let stdin = io::stdin();
    let stdin_is_tty = stdin.is_terminal();
    let mut input = stdin.lock();
    let mut ctx = Ctx {
        out,
        err,
        env: &process_env,
        input: &mut input,
        stdin_is_tty,
        runner: &ProcessRunner,
        http: &UreqHttp::default(),
        platform: Platform::current(),
    };
    run_with(args, &mut ctx)
}

pub fn run_with(args: &[String], ctx: &mut Ctx) -> i32 {
    commands::dispatch(commands::COMMANDS, args, ctx)
}
