use std::io::{self, BufRead, Read, Write};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Invocation {
    pub program: String,
    pub args: Vec<String>,
    pub stdin: Option<String>,
    pub timeout_ms: Option<u64>,
}

/// `code` is `None` when the child was killed (timeout or signal), like Node's `close` event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunResult {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub trait Runner {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub body: String,
}

pub trait Http {
    fn get(&self, url: &str, basic: Option<(&str, &str)>) -> Result<HttpResponse, String>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Mac,
    Linux,
    Windows,
}

impl Platform {
    pub fn current() -> Self {
        if cfg!(target_os = "macos") {
            Self::Mac
        } else if cfg!(windows) {
            Self::Windows
        } else {
            Self::Linux
        }
    }
}

pub struct Ctx<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub env: &'a dyn Fn(&str) -> Option<String>,
    pub input: &'a mut dyn BufRead,
    pub stdin_is_tty: bool,
    pub runner: &'a dyn Runner,
    pub http: &'a dyn Http,
    pub platform: Platform,
}

pub struct ProcessRunner;

const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// A grandchild can keep the pipes open after the child is killed, so output reads stop here.
const DRAIN_AFTER_KILL: Duration = Duration::from_millis(500);

fn drain(mut source: impl Read + Send + 'static) -> mpsc::Receiver<String> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = source.read_to_end(&mut bytes);
        let _ = sender.send(String::from_utf8_lossy(&bytes).into_owned());
    });
    receiver
}

fn collect(output: &mpsc::Receiver<String>, killed_at: Option<Instant>) -> String {
    match killed_at {
        None => output.recv().unwrap_or_default(),
        Some(killed_at) => output
            .recv_timeout((killed_at + DRAIN_AFTER_KILL).saturating_duration_since(Instant::now()))
            .unwrap_or_default(),
    }
}

impl Runner for ProcessRunner {
    fn run(&self, invocation: &Invocation) -> io::Result<RunResult> {
        let mut child = Command::new(&invocation.program)
            .args(&invocation.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        // Readers start before stdin is written so a child filling its output pipe cannot deadlock us.
        let stdout = drain(child.stdout.take().expect("stdout is piped"));
        let stderr = drain(child.stderr.take().expect("stderr is piped"));
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(invocation.stdin.as_deref().unwrap_or("").as_bytes());
        }
        let deadline = invocation
            .timeout_ms
            .map(|ms| Instant::now() + Duration::from_millis(ms));
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Ok(status);
            }
            if deadline.is_some_and(|deadline| Instant::now() >= deadline) {
                let _ = child.kill();
                let _ = child.wait();
                break Err(Instant::now());
            }
            thread::sleep(POLL_INTERVAL);
        };
        let killed_at = status.err();
        Ok(RunResult {
            code: status.ok().and_then(|status| status.code()),
            stdout: collect(&stdout, killed_at),
            stderr: collect(&stderr, killed_at),
        })
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn sh(script: &str, stdin: Option<&str>, timeout_ms: Option<u64>) -> RunResult {
        ProcessRunner
            .run(&Invocation {
                program: "/bin/sh".to_string(),
                args: vec!["-c".to_string(), script.to_string()],
                stdin: stdin.map(str::to_string),
                timeout_ms,
            })
            .unwrap()
    }

    #[test]
    fn passes_stdin_and_collects_output_and_exit_code() {
        let result = sh("cat; echo oops >&2; exit 3", Some("hello"), Some(5000));
        assert_eq!(
            result,
            RunResult {
                code: Some(3),
                stdout: "hello".to_string(),
                stderr: "oops\n".to_string()
            }
        );
    }

    #[test]
    fn a_timed_out_child_has_no_exit_code() {
        assert_eq!(sh("exec sleep 5", None, Some(100)).code, None);
    }

    #[test]
    fn a_grandchild_holding_the_pipes_does_not_block_the_timeout() {
        let started = Instant::now();
        assert_eq!(sh("sleep 5 & sleep 5", None, Some(100)).code, None);
        assert!(started.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn a_missing_program_is_not_found() {
        let error = ProcessRunner
            .run(&Invocation {
                program: "/nonexistent/jat-test-binary".to_string(),
                args: Vec::new(),
                stdin: None,
                timeout_ms: None,
            })
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
