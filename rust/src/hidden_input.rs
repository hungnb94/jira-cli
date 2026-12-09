use std::fmt;
use std::io::{self, BufRead, Read, Write};

const ENTER: [u8; 2] = *b"\r\n";
const CTRL_C: u8 = 0x03;
const BACKSPACE: [u8; 2] = [0x7f, 0x08];

#[derive(Debug)]
pub enum PromptError {
    Cancelled,
    Io(io::Error),
}

impl fmt::Display for PromptError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Cancelled"),
            Self::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for PromptError {}

impl From<io::Error> for PromptError {
    fn from(error: io::Error) -> Self {
        Self::Io(error)
    }
}

/// Same behaviour as `promptHidden` in `src/hidden-input.ts`: a terminal gets a prompt with echo
/// off, anything else gives its first line.
pub fn prompt_hidden(
    question: &str,
    input: &mut dyn BufRead,
    is_tty: bool,
    err: &mut dyn Write,
) -> Result<String, PromptError> {
    if !is_tty {
        writeln!(
            err,
            "stdin is not a terminal; reading the token from the first line of stdin"
        )?;
        return read_first_line(input);
    }
    write!(err, "{question}")?;
    err.flush()?;
    let result = terminal::NoEcho::enable().and_then(|_restore_on_drop| read_hidden(input));
    writeln!(err)?;
    result
}

fn read_first_line(input: &mut dyn BufRead) -> Result<String, PromptError> {
    let mut line = Vec::new();
    input.read_until(b'\n', &mut line)?;
    let line = String::from_utf8_lossy(&line);
    Ok(line
        .split('\n')
        .next()
        .unwrap_or_default()
        .trim()
        .to_string())
}

/// Reads keys typed with the terminal in raw mode, where Enter and Ctrl-C arrive as bytes.
pub fn read_hidden(input: &mut dyn BufRead) -> Result<String, PromptError> {
    let mut value = Vec::new();
    for byte in input.bytes() {
        match byte? {
            key if ENTER.contains(&key) => break,
            CTRL_C => return Err(PromptError::Cancelled),
            key if BACKSPACE.contains(&key) => pop_char(&mut value),
            key => value.push(key),
        }
    }
    Ok(String::from_utf8_lossy(&value).trim().to_string())
}

fn pop_char(value: &mut Vec<u8>) {
    while value.pop().is_some_and(|byte| byte & 0xC0 == 0x80) {}
}

#[cfg(unix)]
mod terminal {
    use std::io;
    use std::process::{Command, Stdio};

    use super::PromptError;

    /// Restores the saved `stty` settings on drop, so an error or Ctrl-C never leaves echo off.
    pub struct NoEcho {
        saved: String,
    }

    fn stty(args: &[&str]) -> io::Result<String> {
        let output = Command::new("stty")
            .args(args)
            .stdin(Stdio::inherit())
            .stderr(Stdio::null())
            .output()?;
        if !output.status.success() {
            return Err(io::Error::other("stty failed"));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    impl NoEcho {
        pub fn enable() -> Result<Self, PromptError> {
            let saved = stty(&["-g"])?;
            let guard = Self { saved };
            stty(&["-echo", "-icanon", "-isig", "min", "1", "time", "0"])?;
            Ok(guard)
        }
    }

    impl Drop for NoEcho {
        fn drop(&mut self) {
            let _ = stty(&[&self.saved]);
        }
    }
}

#[cfg(windows)]
mod terminal {
    use std::ffi::c_void;
    use std::io;

    use super::PromptError;

    const STD_INPUT_HANDLE: u32 = -10i32 as u32;
    const ENABLE_PROCESSED_INPUT: u32 = 0x0001;
    const ENABLE_LINE_INPUT: u32 = 0x0002;
    const ENABLE_ECHO_INPUT: u32 = 0x0004;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetStdHandle(std_handle: u32) -> *mut c_void;
        fn GetConsoleMode(handle: *mut c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(handle: *mut c_void, mode: u32) -> i32;
    }

    /// Restores the saved console mode on drop, so an error or Ctrl-C never leaves echo off.
    pub struct NoEcho {
        handle: *mut c_void,
        saved: u32,
    }

    impl NoEcho {
        pub fn enable() -> Result<Self, PromptError> {
            let mut saved = 0;
            // SAFETY: the handle comes from GetStdHandle and `saved` outlives the call.
            let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
            if unsafe { GetConsoleMode(handle, &mut saved) } == 0 {
                return Err(io::Error::last_os_error().into());
            }
            let raw = saved & !(ENABLE_PROCESSED_INPUT | ENABLE_LINE_INPUT | ENABLE_ECHO_INPUT);
            // SAFETY: same console handle as above.
            if unsafe { SetConsoleMode(handle, raw) } == 0 {
                return Err(io::Error::last_os_error().into());
            }
            Ok(Self { handle, saved })
        }
    }

    impl Drop for NoEcho {
        fn drop(&mut self) {
            // SAFETY: restores the mode read from the same handle in `enable`.
            unsafe { SetConsoleMode(self.handle, self.saved) };
        }
    }
}

#[cfg(not(any(unix, windows)))]
mod terminal {
    use super::PromptError;

    pub struct NoEcho;

    impl NoEcho {
        pub fn enable() -> Result<Self, PromptError> {
            Ok(Self)
        }
    }
}
