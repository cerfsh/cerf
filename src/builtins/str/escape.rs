use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO_ESCAPE: CommandInfo = CommandInfo {
    name: "str.escape",
    description: "Escape characters for a target syntax.",
    usage: "str.escape FORMAT [STRING...]\n\nEscape each input for FORMAT, one of: shell, json, regex, or url.\nshell wraps the value in single quotes, json escapes the string body\nwithout adding quotes, regex escapes metacharacters, and url\npercent-encodes UTF-8. With no STRING, read standard input line by\nline.",
    run: run_escape,
};

pub const COMMAND_INFO_UNESCAPE: CommandInfo = CommandInfo {
    name: "str.unescape",
    description: "Undo escaping for a target syntax.",
    usage: "str.unescape FORMAT [STRING...]\n\nReverse str.escape for FORMAT, one of: shell, json, regex, or url.\nWith no STRING, read standard input line by line. Invalid escapes are\nreported with status 2.",
    run: run_unescape,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Format {
    Shell,
    Json,
    Regex,
    Url,
}

impl Format {
    fn parse(value: &str) -> Result<Self, StrError> {
        match value.to_ascii_lowercase().as_str() {
            "shell" => Ok(Self::Shell),
            "json" => Ok(Self::Json),
            "regex" => Ok(Self::Regex),
            "url" => Ok(Self::Url),
            _ => Err(StrError::usage(format!("unknown format: {}", value))),
        }
    }
}

pub fn run_escape(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO_ESCAPE.name, run(args, false))
}

pub fn run_unescape(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO_UNESCAPE.name, run(args, true))
}

fn run(args: &[String], unescape: bool) -> util::Outcome {
    let (format, rest) = parse_args(args)?;
    util::map_inputs(&rest, |input| {
        if unescape {
            unescape_value(format, input)
        } else {
            Ok(escape_value(format, input))
        }
    })?;
    Ok(0)
}

fn parse_args(args: &[String]) -> Result<(Format, Vec<String>), StrError> {
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;
    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(StrError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    let Some(format) = positionals.first() else {
        return Err(StrError::usage("missing FORMAT"));
    };
    Ok((Format::parse(format)?, positionals[1..].to_vec()))
}

fn escape_value(format: Format, value: &str) -> String {
    match format {
        Format::Shell => shell_escape(value),
        Format::Json => json_escape(value),
        Format::Regex => regex::escape(value),
        Format::Url => url_escape(value),
    }
}

fn unescape_value(format: Format, value: &str) -> Result<String, StrError> {
    match format {
        Format::Shell => shell_unescape(value),
        Format::Json => json_unescape(value),
        Format::Regex => regex_unescape(value),
        Format::Url => url_unescape(value),
    }
}

fn shell_escape(value: &str) -> String {
    format!("'{}'", value.replace('\'', "'\\''"))
}

#[derive(Clone, Copy, PartialEq)]
enum Quote {
    None,
    Single,
    Double,
}

fn shell_unescape(value: &str) -> Result<String, StrError> {
    let mut result = String::new();
    let mut characters = value.chars();
    let mut quote = Quote::None;

    while let Some(character) = characters.next() {
        match quote {
            Quote::Single => {
                if character == '\'' {
                    quote = Quote::None;
                } else {
                    result.push(character);
                }
            }
            Quote::Double => match character {
                '"' => quote = Quote::None,
                '\\' => push_double_quoted_escape(&mut result, characters.next())?,
                other => result.push(other),
            },
            Quote::None => match character {
                '\'' => quote = Quote::Single,
                '"' => quote = Quote::Double,
                '\\' => push_literal_escape(&mut result, characters.next())?,
                other => result.push(other),
            },
        }
    }

    if quote != Quote::None {
        return Err(StrError::usage("unterminated quote"));
    }
    Ok(result)
}

fn push_double_quoted_escape(result: &mut String, escaped: Option<char>) -> Result<(), StrError> {
    let Some(escaped) = escaped else {
        return Err(StrError::usage("trailing backslash"));
    };
    match escaped {
        // Inside double quotes a backslash only escapes these characters.
        '"' | '\\' | '$' | '`' => result.push(escaped),
        '\n' => {}
        // Before anything else, including ordinary letters, it is literal.
        other => {
            result.push('\\');
            result.push(other);
        }
    }
    Ok(())
}

fn push_literal_escape(result: &mut String, escaped: Option<char>) -> Result<(), StrError> {
    let Some(escaped) = escaped else {
        return Err(StrError::usage("trailing backslash"));
    };
    // Outside quotes a backslash before a newline is a line continuation and
    // both characters are removed.
    if escaped != '\n' {
        result.push(escaped);
    }
    Ok(())
}

fn json_escape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    for character in value.chars() {
        match character {
            '"' => result.push_str("\\\""),
            '\\' => result.push_str("\\\\"),
            '\n' => result.push_str("\\n"),
            '\r' => result.push_str("\\r"),
            '\t' => result.push_str("\\t"),
            '\u{08}' => result.push_str("\\b"),
            '\u{0c}' => result.push_str("\\f"),
            control if (control as u32) < 0x20 => {
                result.push_str(&format!("\\u{:04x}", control as u32));
            }
            other => result.push(other),
        }
    }
    result
}

fn json_unescape(value: &str) -> Result<String, StrError> {
    let mut result = String::new();
    let mut characters = value.chars();

    while let Some(character) = characters.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        let Some(escaped) = characters.next() else {
            return Err(StrError::usage("trailing backslash"));
        };
        match escaped {
            '"' => result.push('"'),
            '\\' => result.push('\\'),
            '/' => result.push('/'),
            'b' => result.push('\u{08}'),
            'f' => result.push('\u{0c}'),
            'n' => result.push('\n'),
            'r' => result.push('\r'),
            't' => result.push('\t'),
            'u' => {
                let code = read_hex4(&mut characters)?;
                let character = if (0xd800..=0xdbff).contains(&code) {
                    // A high surrogate must be followed by a low surrogate.
                    match (characters.next(), characters.next()) {
                        (Some('\\'), Some('u')) => {}
                        _ => {
                            return Err(StrError::usage(
                                "high surrogate is not followed by a low surrogate",
                            ));
                        }
                    }
                    let low = read_hex4(&mut characters)?;
                    if !(0xdc00..=0xdfff).contains(&low) {
                        return Err(StrError::usage("invalid low surrogate"));
                    }
                    0x10000 + ((code - 0xd800) << 10) + (low - 0xdc00)
                } else {
                    code
                };
                let Some(character) = char::from_u32(character) else {
                    return Err(StrError::usage(format!(
                        "invalid unicode escape: \\u{:04x}",
                        code
                    )));
                };
                result.push(character);
            }
            other => return Err(StrError::usage(format!("invalid escape: \\{}", other))),
        }
    }
    Ok(result)
}

fn read_hex4(characters: &mut std::str::Chars<'_>) -> Result<u32, StrError> {
    let mut digits = String::with_capacity(4);
    for _ in 0..4 {
        let Some(digit) = characters.next() else {
            return Err(StrError::usage("incomplete unicode escape"));
        };
        digits.push(digit);
        if !digit.is_ascii_hexdigit() {
            return Err(StrError::usage(format!(
                "invalid unicode escape: \\u{}",
                digits
            )));
        }
    }
    u32::from_str_radix(&digits, 16)
        .map_err(|_| StrError::usage(format!("invalid unicode escape: \\u{}", digits)))
}

fn regex_unescape(value: &str) -> Result<String, StrError> {
    let mut result = String::new();
    let mut characters = value.chars();
    while let Some(character) = characters.next() {
        if character != '\\' {
            result.push(character);
            continue;
        }
        match characters.next() {
            Some(escaped) if !escaped.is_alphanumeric() => result.push(escaped),
            Some(escaped) => {
                return Err(StrError::usage(format!("invalid escape: \\{}", escaped)));
            }
            None => return Err(StrError::usage("trailing backslash")),
        }
    }
    Ok(result)
}

fn url_escape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    for &byte in value.as_bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            result.push(byte as char);
        } else {
            result.push_str(&format!("%{:02X}", byte));
        }
    }
    result
}

fn url_unescape(value: &str) -> Result<String, StrError> {
    let bytes = value.as_bytes();
    let mut result = Vec::with_capacity(bytes.len());
    let mut index = 0;

    while index < bytes.len() {
        if bytes[index] != b'%' {
            result.push(bytes[index]);
            index += 1;
            continue;
        }
        let Some(hex) = value.get(index + 1..index + 3) else {
            return Err(StrError::usage("incomplete percent escape"));
        };
        if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(StrError::usage(format!("invalid percent escape: %{}", hex)));
        }
        let byte = u8::from_str_radix(hex, 16)
            .map_err(|_| StrError::usage(format!("invalid percent escape: %{}", hex)))?;
        result.push(byte);
        index += 3;
    }

    String::from_utf8(result)
        .map_err(|_| StrError::usage("percent escapes do not form valid UTF-8"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn shell_escaping_round_trips() {
        for value in ["", "plain", "it's", "a b\tc", "\"quoted\""] {
            let escaped = shell_escape(value);
            assert_eq!(shell_unescape(&escaped).unwrap(), value, "{escaped}");
        }
    }

    #[test]
    fn shell_escaping_quotes_the_whole_value() {
        assert_eq!(shell_escape("it's"), "'it'\\''s'");
        assert_eq!(shell_escape("a b"), "'a b'");
    }

    #[test]
    fn shell_unescaping_rejects_unterminated_quotes() {
        assert_eq!(shell_unescape("'oops").unwrap_err().code, 2);
    }

    #[test]
    fn shell_unescaping_distinguishes_quoting() {
        assert_eq!(shell_unescape(r"a\nb").unwrap(), "anb");
        assert_eq!(shell_unescape(r#""a\nb""#).unwrap(), r"a\nb");
        assert_eq!(shell_unescape(r#""a\"b""#).unwrap(), r#"a"b"#);
        assert_eq!(shell_unescape(r#""a\\b""#).unwrap(), r"a\b");
        assert_eq!(shell_unescape(r#""a\$b""#).unwrap(), "a$b");
        assert_eq!(shell_unescape(r"'a\nb'").unwrap(), r"a\nb");
    }

    #[test]
    fn shell_unescaping_joins_unquoted_continued_lines() {
        assert_eq!(shell_unescape("a\\\nb").unwrap(), "ab");
        assert_eq!(shell_unescape("'a\\\nb'").unwrap(), "a\\\nb");
        assert_eq!(shell_unescape("\"a\\\nb\"").unwrap(), "ab");
    }

    #[test]
    fn json_escaping_round_trips() {
        for value in [
            "",
            "plain",
            "a\"b",
            "back\\slash",
            "line\nbreak",
            "tab\t",
            "emoji 😀",
        ] {
            let escaped = json_escape(value);
            assert_eq!(json_unescape(&escaped).unwrap(), value, "{escaped}");
        }
    }

    #[test]
    fn json_unescaping_handles_unicode_escapes_and_surrogates() {
        assert_eq!(json_unescape("\\u0041").unwrap(), "A");
        assert_eq!(json_unescape("\\uD83D\\uDE00").unwrap(), "😀");
        assert_eq!(json_unescape("\\uD83D").unwrap_err().code, 2);
    }

    #[test]
    fn json_unescaping_rejects_non_hex_unicode_digits() {
        for escape in ["\\u+041", "\\u-041", "\\u00G1", "\\u 041", "\\u0x41"] {
            assert_eq!(json_unescape(escape).unwrap_err().code, 2, "{escape}");
        }
    }

    #[test]
    fn json_unescaping_rejects_unknown_escapes() {
        assert_eq!(json_unescape("\\q").unwrap_err().code, 2);
    }

    #[test]
    fn regex_escaping_round_trips() {
        for value in ["", "a.b*c", "[x](y)", "1+1=2?"] {
            let escaped = regex::escape(value);
            assert_eq!(regex_unescape(&escaped).unwrap(), value, "{escaped}");
        }
    }

    #[test]
    fn regex_unescaping_rejects_classes() {
        assert_eq!(regex_unescape("\\d").unwrap_err().code, 2);
        assert_eq!(regex_unescape("\\").unwrap_err().code, 2);
    }

    #[test]
    fn url_escaping_round_trips() {
        for value in ["", "plain", "a b", "a/b?c=d&e", "é"] {
            let escaped = url_escape(value);
            assert_eq!(url_unescape(&escaped).unwrap(), value, "{escaped}");
        }
    }

    #[test]
    fn url_escaping_percent_encodes_the_unreserved_set() {
        assert_eq!(url_escape("a b/c?"), "a%20b%2Fc%3F");
        assert_eq!(url_escape("a+b"), "a%2Bb");
    }

    #[test]
    fn url_unescaping_rejects_bad_escapes() {
        assert_eq!(url_unescape("%ZZ").unwrap_err().code, 2);
        assert_eq!(url_unescape("%+A").unwrap_err().code, 2);
        assert_eq!(url_unescape("%-A").unwrap_err().code, 2);
        assert_eq!(url_unescape("%2").unwrap_err().code, 2);
        assert_eq!(url_unescape("%FF").unwrap_err().code, 2);
    }

    #[test]
    fn url_unescaping_decodes_ascii_hex_digits() {
        assert_eq!(url_unescape("%0A").unwrap(), "\n");
        assert_eq!(url_unescape("a%20b").unwrap(), "a b");
    }

    #[test]
    fn missing_or_unknown_formats_are_usage_errors() {
        assert_eq!(run(&args(&[]), false).unwrap_err().code, 2);
        assert_eq!(run(&args(&["yaml", "x"]), false).unwrap_err().code, 2);
    }
}
