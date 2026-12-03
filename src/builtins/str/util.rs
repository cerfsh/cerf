use crate::builtins::stdin::Stdin;
use crate::engine::ExecutionResult;
use regex::{Regex, RegexBuilder};
use std::io::{self, BufRead, Read, Write};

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
            code: 2,
            message: message.into(),
        }
    }
}

pub type Outcome = Result<i32, StrError>;

/// A record is buffered before it reaches the visitor, so cap how large one
/// record can grow. An unterminated or oversized record must not let a
/// producer drive memory use without bound.
const MAX_RECORD_BYTES: usize = 8 * 1024 * 1024;

pub fn report(command: &str, outcome: Outcome) -> (ExecutionResult, i32) {
    match outcome {
        Ok(code) => (ExecutionResult::KeepRunning, code),
        Err(error) => {
            eprintln!("cerf: {}: {}", command, error.message);
            (ExecutionResult::KeepRunning, error.code)
        }
    }
}

/// Writes lines as they are produced so streamed input reaches the terminal
/// before standard input ends.
pub struct LineSink {
    handle: io::StdoutLock<'static>,
}

impl LineSink {
    pub fn new() -> Self {
        Self {
            handle: io::stdout().lock(),
        }
    }

    pub fn line(&mut self, value: &str) -> Result<(), StrError> {
        self.write_line(|out| out.write_all(value.as_bytes()))
    }

    pub fn write_line(
        &mut self,
        write: impl FnOnce(&mut io::StdoutLock<'_>) -> io::Result<()>,
    ) -> Result<(), StrError> {
        write(&mut self.handle)
            .and_then(|()| self.handle.write_all(b"\n"))
            .map_err(|error| StrError::runtime(format!("write error: {}", error)))
    }

    pub fn finish(mut self) -> Result<(), StrError> {
        self.handle
            .flush()
            .map_err(|error| StrError::runtime(format!("write error: {}", error)))
    }
}

impl Default for LineSink {
    fn default() -> Self {
        Self::new()
    }
}

/// Visit each input in turn: the operands, or standard input one line at a
/// time when there are none. Returning `false` from `visit` stops early.
///
/// A stream that cannot rewind is read without read-ahead, so records the
/// visitor did not reach, whether it stopped early or failed, stay available
/// to later commands.
pub fn for_each_input<F>(operands: &[String], mut visit: F) -> Result<(), StrError>
where
    F: FnMut(&str) -> Result<bool, StrError>,
{
    if !operands.is_empty() {
        for operand in operands {
            if !visit(operand)? {
                break;
            }
        }
        return Ok(());
    }

    let mut source =
        Stdin::open().map_err(|error| StrError::runtime(format!("read error: {}", error)))?;
    source.with_buffer(|reader| visit_lines(reader, visit))
}

fn visit_lines<R, F>(mut reader: R, mut visit: F) -> Result<(), StrError>
where
    R: BufRead,
    F: FnMut(&str) -> Result<bool, StrError>,
{
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        let read = reader
            .by_ref()
            .take((MAX_RECORD_BYTES + 1) as u64)
            .read_until(b'\n', &mut buffer)
            .map_err(|error| StrError::runtime(format!("read error: {}", error)))?;
        if read == 0 {
            break;
        }
        if buffer.len() > MAX_RECORD_BYTES && buffer.last() != Some(&b'\n') {
            // Leave stdin at the next record without buffering the rejected tail.
            reader.skip_until(b'\n').map_err(|error| {
                StrError::runtime(format!(
                    "read error discarding oversized input record: {error}"
                ))
            })?;
            return Err(StrError::runtime(format!(
                "input record exceeds {} bytes",
                MAX_RECORD_BYTES
            )));
        }
        // Only a carriage return that precedes the newline belongs to a CRLF
        // delimiter; a carriage return at end of input is data.
        if buffer.last() == Some(&b'\n') {
            buffer.pop();
            if buffer.last() == Some(&b'\r') {
                buffer.pop();
            }
        }
        let line = String::from_utf8_lossy(&buffer);
        if !visit(&line)? {
            break;
        }
    }
    Ok(())
}

/// Map each input to one output line, writing as the lines are produced.
pub fn map_inputs<F>(operands: &[String], mut transform: F) -> Result<(), StrError>
where
    F: FnMut(&str) -> Result<String, StrError>,
{
    let mut sink = LineSink::new();
    for_each_input(operands, |input| {
        sink.line(&transform(input)?)?;
        Ok(true)
    })?;
    sink.finish()
}

#[cfg(test)]
fn split_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut lines = Vec::new();
    let mut segments = text.split('\n').peekable();
    while let Some(segment) = segments.next() {
        // A terminating newline ends the last line; it does not start a new
        // one.
        let terminated = segments.peek().is_some();
        if !terminated && segment.is_empty() {
            break;
        }
        // A carriage return is only part of the delimiter when it precedes a
        // newline; at the end of input it is data.
        let line = if terminated {
            segment.strip_suffix('\r').unwrap_or(segment)
        } else {
            segment
        };
        lines.push(line.to_string());
    }
    lines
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
    fn a_carriage_return_at_the_end_of_input_is_data() {
        assert_eq!(split_lines("a\r"), vec!["a\r"]);
        assert_eq!(split_lines("a\r\nb\r"), vec!["a", "b\r"]);
    }

    #[test]
    fn reader_lines_match_whole_input_splitting() {
        let mut reader = io::Cursor::new(b"a\r\nb\r".as_slice());
        let mut lines = Vec::new();
        visit_lines(&mut reader, |line| {
            lines.push(line.to_string());
            Ok(true)
        })
        .unwrap();
        assert_eq!(lines, split_lines("a\r\nb\r"));
    }

    #[test]
    fn visiting_lines_stops_when_the_callback_returns_false() {
        let mut reader = io::Cursor::new(b"a\nb\nc\n".as_slice());
        let mut lines = Vec::new();
        visit_lines(&mut reader, |line| {
            lines.push(line.to_string());
            Ok(line != "b")
        })
        .unwrap();
        assert_eq!(lines, vec!["a", "b"]);
    }

    #[test]
    fn an_oversized_record_is_rejected_and_discarded() {
        let mut input = vec![b'x'; MAX_RECORD_BYTES + 1];
        input.extend_from_slice(b"suffix\nnext\n");
        let mut reader = io::Cursor::new(input);
        let error = visit_lines(&mut reader, |_| Ok(true)).unwrap_err();
        assert_eq!(error.code, 2);
        assert!(
            error.message.contains("record exceeds"),
            "unexpected error: {}",
            error.message
        );

        let mut next_line = String::new();
        reader.read_line(&mut next_line).unwrap();
        assert_eq!(next_line, "next\n");
    }

    #[test]
    fn signed_integers_are_recognized() {
        assert!(is_signed_integer("-1"));
        assert!(is_signed_integer("42"));
        assert!(!is_signed_integer("4x"));
        assert!(!is_signed_integer("--"));
    }

    #[test]
    fn runtime_errors_are_not_reported_as_no_match() {
        assert_eq!(StrError::runtime("unreadable").code, 2);
    }
}
