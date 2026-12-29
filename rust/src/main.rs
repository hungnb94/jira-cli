use std::io::{self, Write};
use std::process;

fn main() {
    let args: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
    let mut out = io::stdout().lock();
    let mut err = io::stderr().lock();
    let code = jira::run(&args, &mut out, &mut err);
    // process::exit skips destructors, so buffered output must be flushed first.
    let _ = out.flush();
    let _ = err.flush();
    process::exit(code);
}
