use crate::builtins::str::util::StrError;
pub use crate::builtins::str::util::{LineSink, for_each_input, map_inputs, report};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

/// An error raised by a `fmt.*` command. The underlying line-oriented input
/// layer is shared with `str.*`, so the error type is shared as well.
pub type FmtError = StrError;
pub type Outcome = Result<i32, FmtError>;

/// Upper bound for a single formatted line's requested width. Without a cap a
/// typo such as `fmt.pad -w 1000000000` could allocate an enormous line.
pub const MAX_WIDTH: usize = 1_000_000;

/// Upper bound for `fmt.indent --size`.
pub const MAX_INDENT: usize = 1_000_000;

/// Upper bound for one `fmt.pad` result, covering the input text plus every
/// repeated fill cluster. A one-column fill can still contain many bytes.
pub const MAX_PAD_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of fraction digits accepted by `fmt.num --decimals`.
pub const MAX_NUM_DECIMALS: usize = 1_000;

/// Maximum number of digits accepted in one `fmt.num` operand.
pub const MAX_NUM_DIGITS: usize = 4_096;

/// Maximum number of fraction digits accepted by `fmt.bytes --decimals`.
pub const MAX_BYTE_DECIMALS: usize = 9;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Align {
    #[default]
    Left,
    Right,
    Center,
}

impl Align {
    pub fn parse(value: &str) -> Result<Self, FmtError> {
        match value {
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "center" => Ok(Self::Center),
            _ => Err(FmtError::usage(format!("unknown alignment: {}", value))),
        }
    }
}

/// Display width in terminal columns, counting extended grapheme clusters.
pub fn display_width(text: &str) -> usize {
    text.graphemes(true).map(|grapheme| grapheme.width()).sum()
}

/// Pad text with `fill` until it occupies `width` display columns.
pub fn pad_text(text: &str, width: usize, align: Align, fill: &str) -> Result<String, FmtError> {
    let used = display_width(text);
    if used >= width {
        check_pad_output_size(text.len())?;
        return Ok(text.to_string());
    }

    let padding = width - used;
    let padding_bytes = padding
        .checked_mul(fill.len())
        .ok_or_else(|| pad_output_too_large())?;
    let total_bytes = text
        .len()
        .checked_add(padding_bytes)
        .ok_or_else(|| pad_output_too_large())?;
    check_pad_output_size(total_bytes)?;

    let (left, right) = match align {
        Align::Left => (0, padding),
        Align::Right => (padding, 0),
        Align::Center => (padding / 2, padding - padding / 2),
    };
    let mut result = String::with_capacity(total_bytes);
    for _ in 0..left {
        result.push_str(fill);
    }
    result.push_str(text);
    for _ in 0..right {
        result.push_str(fill);
    }
    Ok(result)
}

fn check_pad_output_size(bytes: usize) -> Result<(), FmtError> {
    if bytes > MAX_PAD_OUTPUT_BYTES {
        Err(pad_output_too_large())
    } else {
        Ok(())
    }
}

fn pad_output_too_large() -> FmtError {
    FmtError::usage(format!(
        "padded output exceeds {} bytes",
        MAX_PAD_OUTPUT_BYTES
    ))
}

/// Return the longest prefix that fits in `max_width` columns without
/// splitting a grapheme cluster.
pub fn take_width(text: &str, max_width: usize) -> &str {
    let mut width: usize = 0;
    for (index, grapheme) in text.grapheme_indices(true) {
        let grapheme_width = grapheme.width();
        if width.saturating_add(grapheme_width) > max_width {
            return &text[..index];
        }
        width += grapheme_width;
    }
    text
}

/// Split text into chunks no wider than `width` columns. A single grapheme
/// wider than `width` is emitted on its own.
pub fn split_width(text: &str, width: usize) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    if width == 0 {
        return text.graphemes(true).collect();
    }

    let mut chunks = Vec::new();
    let mut start = 0;
    let mut used: usize = 0;
    for (index, grapheme) in text.grapheme_indices(true) {
        let grapheme_width = grapheme.width();
        if used > 0 && used.saturating_add(grapheme_width) > width {
            chunks.push(&text[start..index]);
            start = index;
            used = 0;
        }
        used += grapheme_width;
    }
    if start < text.len() {
        chunks.push(&text[start..]);
    }
    chunks
}

/// Width of leading whitespace with tabs expanded at 8-column tab stops.
pub fn indent_column_width(prefix: &str) -> usize {
    let mut column = 0;
    for grapheme in prefix.graphemes(true) {
        if grapheme == "\t" {
            column += 8 - (column % 8);
        } else {
            column += grapheme.width();
        }
    }
    column
}

/// Parse a width option and enforce the per-line allocation cap.
pub fn parse_width(value: &str, option: &str) -> Result<usize, FmtError> {
    let width: usize = value
        .parse()
        .map_err(|_| FmtError::usage(format!("invalid {}: {}", option, value)))?;
    if width > MAX_WIDTH {
        return Err(FmtError::usage(format!(
            "{} exceeds maximum of {}: {}",
            option, MAX_WIDTH, value
        )));
    }
    Ok(width)
}

/// True when the token is a signed integer, so `fmt.bytes -1` is treated as
/// an operand instead of an unknown option.
pub fn is_integer_like(value: &str) -> bool {
    let digits = value
        .strip_prefix('+')
        .or_else(|| value.strip_prefix('-'))
        .unwrap_or(value);
    !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit())
}

/// True when the token is a plain signed decimal, so `fmt.num -1.5` is
/// treated as an operand instead of an unknown option.
pub fn is_decimal_like(value: &str) -> bool {
    let digits = value
        .strip_prefix('+')
        .or_else(|| value.strip_prefix('-'))
        .unwrap_or(value);
    if digits.is_empty() {
        return false;
    }

    let mut dots = 0;
    let mut digit_count = 0;
    for byte in digits.bytes() {
        match byte {
            b'0'..=b'9' => digit_count += 1,
            b'.' => {
                dots += 1;
                if dots > 1 {
                    return false;
                }
            }
            _ => return false,
        }
    }
    digit_count > 0
}

/// Parse a non-negative integer option with an upper bound.
pub fn parse_bounded(value: &str, option: &str, max: usize) -> Result<usize, FmtError> {
    let number: usize = value
        .parse()
        .map_err(|_| FmtError::usage(format!("invalid {}: {}", option, value)))?;
    if number > max {
        return Err(FmtError::usage(format!(
            "{} exceeds maximum of {}: {}",
            option, max, value
        )));
    }
    Ok(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_width_counts_columns_not_characters() {
        assert_eq!(display_width("abc"), 3);
        assert_eq!(display_width("日本"), 4);
        assert_eq!(display_width("e\u{301}"), 1);
    }

    #[test]
    fn take_width_never_splits_a_grapheme() {
        assert_eq!(take_width("abcdef", 3), "abc");
        assert_eq!(take_width("日本語", 4), "日本");
        assert_eq!(take_width("日本語", 3), "日");
        assert_eq!(take_width("e\u{301}x", 1), "e\u{301}");
        assert_eq!(take_width("abc", 100), "abc");
    }

    #[test]
    fn split_width_keeps_wide_graphemes_whole() {
        assert_eq!(split_width("abcdef", 2), vec!["ab", "cd", "ef"]);
        assert_eq!(split_width("日本語", 4), vec!["日本", "語"]);
        assert_eq!(split_width("日本語", 1), vec!["日", "本", "語"]);
    }

    #[test]
    fn tab_stops_expand_to_eight_columns() {
        assert_eq!(indent_column_width(""), 0);
        assert_eq!(indent_column_width("  "), 2);
        assert_eq!(indent_column_width("\t"), 8);
        assert_eq!(indent_column_width(" \t"), 8);
        assert_eq!(indent_column_width("\t "), 9);
    }

    #[test]
    fn signed_tokens_are_recognized_as_operands() {
        assert!(is_integer_like("-1"));
        assert!(is_integer_like("+42"));
        assert!(!is_integer_like("-1.5"));
        assert!(!is_integer_like("-"));
        assert!(is_decimal_like("-1.5"));
        assert!(is_decimal_like(".5"));
        assert!(is_decimal_like("5."));
        assert!(!is_decimal_like("1.2.3"));
        assert!(!is_decimal_like("-"));
    }

    #[test]
    fn bounded_options_reject_negative_and_oversized_values() {
        assert_eq!(parse_bounded("3", "--decimals", 9).unwrap(), 3);
        assert!(parse_bounded("-1", "--decimals", 9).is_err());
        assert!(parse_bounded("10", "--decimals", 9).is_err());
        assert!(parse_width("1000001", "--width").is_err());
    }
}
