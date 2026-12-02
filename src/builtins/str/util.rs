use crate::engine::ExecutionResult;
use regex::{Regex, RegexBuilder};
use std::io::{self, Read, Write};

/// An error raised by a `str.*` command, carrying the status it should exit
/// with so usage failures can be told apart from "no match".
#[derive(Debug)]
pub struct StrError {
    pub code: i32,
    pub message: String,
}

impl StrError {
    pub fn usage(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }

    pub fn runtime(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
        }
    }
}

pub type Outcome = Result<i32, StrError>;

pub fn report(command: &str, outcome: Outcome) -> (ExecutionResult, i32) {
    match outcome {
        Ok(code) => (ExecutionResult::KeepRunning, code),
        Err(error) => {
            eprintln!("cerf: {}: {}", command, error.message);
            (ExecutionResult::KeepRunning, error.code)
        }
    }
}

/// The strings a command works on: its operands, or standard input split into
/// lines when it has none.
pub fn read_inputs(operands: &[String]) -> Result<Vec<String>, StrError> {
    if !operands.is_empty() {
        return Ok(operands.to_vec());
    }

    let mut raw = Vec::new();
    io::stdin()
        .read_to_end(&mut raw)
        .map_err(|error| StrError::runtime(format!("read error: {}", error)))?;
    Ok(split_lines(&String::from_utf8_lossy(&raw)))
}

fn split_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines: Vec<String> = text
        .split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line).to_string())
        .collect();
    // A terminating newline ends the last line; it does not start a new one.
    if text.ends_with('\n') {
        lines.pop();
    }
    lines
}

pub fn write_lines<I, S>(values: I) -> Result<(), StrError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let stdout = io::stdout();
    let mut handle = stdout.lock();
    for value in values {
        writeln!(handle, "{}", value.as_ref())
            .map_err(|error| StrError::runtime(format!("write error: {}", error)))?;
    }
    handle
        .flush()
        .map_err(|error| StrError::runtime(format!("write error: {}", error)))
}

pub fn compile(pattern: &str, ignore_case: bool) -> Result<Regex, StrError> {
    RegexBuilder::new(pattern)
        .case_insensitive(ignore_case)
        .build()
        .map_err(|error| StrError::usage(format!("invalid pattern: {}", error)))
}

/// True when the token is a signed integer, so negative operands such as
/// `str.slice -1` are not mistaken for options.
pub fn is_signed_integer(value: &str) -> bool {
    value.parse::<isize>().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_input_has_no_lines() {
        assert!(split_lines("").is_empty());
    }

    #[test]
    fn trailing_newline_does_not_add_a_line() {
        assert_eq!(split_lines("a\nb\n"), vec!["a", "b"]);
        assert_eq!(split_lines("a\nb"), vec!["a", "b"]);
    }

    #[test]
    fn blank_lines_are_preserved() {
        assert_eq!(split_lines("a\n\nb\n"), vec!["a", "", "b"]);
        assert_eq!(split_lines("\n"), vec![""]);
    }

    #[test]
    fn carriage_returns_are_stripped_with_the_newline() {
        assert_eq!(split_lines("a\r\nb\r\n"), vec!["a", "b"]);
    }

    #[test]
    fn signed_integers_are_recognized() {
        assert!(is_signed_integer("-1"));
        assert!(is_signed_integer("42"));
        assert!(!is_signed_integer("4x"));
        assert!(!is_signed_integer("--"));
    }
}
