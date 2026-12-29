use std::io::Cursor;

use jira::hidden_input::{PromptError, prompt_hidden, read_hidden};

const NOT_A_TERMINAL: &str =
    "stdin is not a terminal; reading the token from the first line of stdin\n";

fn prompt_piped(stdin: &str) -> (Result<String, PromptError>, String) {
    let mut input = Cursor::new(stdin.as_bytes().to_vec());
    let mut err = Vec::new();
    let result = prompt_hidden(
        "Jira API token (input hidden): ",
        &mut input,
        false,
        &mut err,
    );
    (result, String::from_utf8(err).unwrap())
}

#[test]
fn piped_stdin_gives_the_trimmed_first_line_and_says_so_on_stderr() {
    let (result, err) = prompt_piped("  secret-token \nsecond line\n");
    assert_eq!(result.unwrap(), "secret-token");
    assert_eq!(err, NOT_A_TERMINAL);
}

#[test]
fn piped_stdin_without_a_newline_or_empty_is_read_whole() {
    assert_eq!(prompt_piped("tok").0.unwrap(), "tok");
    assert_eq!(prompt_piped("").0.unwrap(), "");
    assert_eq!(prompt_piped("tok\r\n").0.unwrap(), "tok");
}

fn typed(keys: &[u8]) -> Result<String, PromptError> {
    read_hidden(&mut Cursor::new(keys.to_vec()))
}

#[test]
fn typed_keys_stop_at_enter_and_honour_backspace() {
    assert_eq!(typed(b"ab\x7fc\rignored").unwrap(), "ac");
    assert_eq!(typed(b"x\x08y\n").unwrap(), "y");
    assert_eq!(
        typed(" t\u{e9}\u{e9}\x7f \r".as_bytes()).unwrap(),
        "t\u{e9}"
    );
    assert_eq!(typed(b"\x7f\x7fz\r").unwrap(), "z");
}

#[test]
fn ctrl_c_cancels() {
    let error = typed(b"abc\x03def\r").unwrap_err();
    assert!(matches!(error, PromptError::Cancelled));
    assert_eq!(error.to_string(), "Cancelled");
}

#[test]
fn end_of_input_ends_the_typed_token() {
    assert_eq!(typed(b"abc").unwrap(), "abc");
}
