use super::model::JsonValue;
use indexmap::IndexMap;

pub const MAX_DEPTH: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParseErrorKind {
    Syntax,
    DuplicateKey,
    Depth,
    Encoding,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseError {
    pub kind: ParseErrorKind,
    byte: usize,
    message: String,
}

impl ParseError {
    fn new(kind: ParseErrorKind, byte: usize, message: impl Into<String>) -> Self {
        Self {
            kind,
            byte,
            message: message.into(),
        }
    }

    /// Render a useful location for either a valid UTF-8 document or an
    /// encoding error. Byte offsets always refer to the original input.
    pub fn describe(&self, input: &[u8]) -> String {
        let Ok(text) = std::str::from_utf8(input) else {
            return format!("byte {}: {}", self.byte, self.message);
        };
        let (text, base) = match text.strip_prefix('\u{feff}') {
            Some(text) => (text, '\u{feff}'.len_utf8()),
            None => (text, 0),
        };
        let offset = self.byte.saturating_sub(base).min(text.len());
        let before = &text[..offset];
        let line = before.bytes().filter(|byte| *byte == b'\n').count() + 1;
        let column = before
            .rsplit_once('\n')
            .map_or(before, |(_, tail)| tail)
            .chars()
            .count()
            + 1;
        format!("line {}, column {}: {}", line, column, self.message)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StringError {
    pub offset: usize,
    pub message: &'static str,
}

/// Decode a JSON string starting at `start`, returning its value and the byte
/// immediately after the closing quote. Used by both document parsing and
/// quoted path keys so both accept exactly the same escapes.
pub(crate) fn scan_string(source: &str, start: usize) -> Result<(String, usize), StringError> {
    let bytes = source.as_bytes();
    if bytes.get(start) != Some(&b'"') {
        return Err(StringError {
            offset: start,
            message: "expected a string",
        });
    }

    let mut position = start + 1;
    let mut value = String::new();
    loop {
        let Some(&byte) = bytes.get(position) else {
            return Err(StringError {
                offset: position,
                message: "unterminated string",
            });
        };
        match byte {
            b'"' => return Ok((value, position + 1)),
            b'\\' => {
                let escape_offset = position;
                position += 1;
                let Some(&escape) = bytes.get(position) else {
                    return Err(StringError {
                        offset: position,
                        message: "unterminated string escape",
                    });
                };
                position += 1;
                match escape {
                    b'"' => value.push('"'),
                    b'\\' => value.push('\\'),
                    b'/' => value.push('/'),
                    b'b' => value.push('\u{0008}'),
                    b'f' => value.push('\u{000c}'),
                    b'n' => value.push('\n'),
                    b'r' => value.push('\r'),
                    b't' => value.push('\t'),
                    b'u' => {
                        let first = read_hex_quad(bytes, position).ok_or(StringError {
                            offset: position,
                            message: "invalid \\u escape",
                        })?;
                        position += 4;
                        let scalar = if (0xd800..=0xdbff).contains(&first) {
                            if bytes.get(position..position + 2) != Some(b"\\u") {
                                return Err(StringError {
                                    offset: position,
                                    message: "high surrogate is not followed by a low surrogate",
                                });
                            }
                            let second = read_hex_quad(bytes, position + 2).ok_or(StringError {
                                offset: position + 2,
                                message: "invalid \\u escape",
                            })?;
                            if !(0xdc00..=0xdfff).contains(&second) {
                                return Err(StringError {
                                    offset: position,
                                    message: "high surrogate is not followed by a low surrogate",
                                });
                            }
                            position += 6;
                            0x10000
                                + ((u32::from(first) - 0xd800) << 10)
                                + (u32::from(second) - 0xdc00)
                        } else if (0xdc00..=0xdfff).contains(&first) {
                            return Err(StringError {
                                offset: escape_offset,
                                message: "unpaired low surrogate in string",
                            });
                        } else {
                            u32::from(first)
                        };
                        let character = char::from_u32(scalar).ok_or(StringError {
                            offset: escape_offset,
                            message: "invalid Unicode scalar value",
                        })?;
                        value.push(character);
                    }
                    _ => {
                        return Err(StringError {
                            offset: escape_offset,
                            message: "invalid string escape",
                        });
                    }
                }
            }
            0x00..=0x1f => {
                return Err(StringError {
                    offset: position,
                    message: "unescaped control character in string",
                });
            }
            _ => {
                let run_start = position;
                while let Some(&byte) = bytes.get(position) {
                    if byte == b'"' || byte == b'\\' || byte < 0x20 {
                        break;
                    }
                    position += 1;
                }
                // Only ASCII delimiters stop this scan, so the slice ends on
                // a UTF-8 character boundary.
                value.push_str(&source[run_start..position]);
            }
        }
    }
}

fn read_hex_quad(bytes: &[u8], start: usize) -> Option<u16> {
    let digits = bytes.get(start..start + 4)?;
    let mut value = 0u16;
    for &digit in digits {
        let nibble = match digit {
            b'0'..=b'9' => u16::from(digit - b'0'),
            b'a'..=b'f' => u16::from(digit - b'a') + 10,
            b'A'..=b'F' => u16::from(digit - b'A') + 10,
            _ => return None,
        };
        value = (value << 4) | nibble;
    }
    Some(value)
}

pub fn parse_document(input: &[u8]) -> Result<JsonValue, ParseError> {
    let source = std::str::from_utf8(input).map_err(|error| {
        ParseError::new(
            ParseErrorKind::Encoding,
            error.valid_up_to(),
            "invalid UTF-8 in JSON input",
        )
    })?;
    let (source, base) = match source.strip_prefix('\u{feff}') {
        Some(source) => (source, '\u{feff}'.len_utf8()),
        None => (source, 0),
    };
    let mut parser = Parser {
        source,
        bytes: source.as_bytes(),
        position: 0,
        base,
    };
    parser.skip_whitespace();
    let value = parser.parse_value(0)?;
    parser.skip_whitespace();
    if parser.position != parser.bytes.len() {
        return Err(parser.error("trailing content after JSON value"));
    }
    Ok(value)
}

struct Parser<'a> {
    source: &'a str,
    bytes: &'a [u8],
    position: usize,
    base: usize,
}

impl Parser<'_> {
    fn error(&self, message: impl Into<String>) -> ParseError {
        self.error_at(self.position, ParseErrorKind::Syntax, message)
    }

    fn error_at(
        &self,
        position: usize,
        kind: ParseErrorKind,
        message: impl Into<String>,
    ) -> ParseError {
        ParseError::new(kind, self.base + position, message)
    }

    fn skip_whitespace(&mut self) {
        while matches!(
            self.bytes.get(self.position),
            Some(b' ' | b'\t' | b'\n' | b'\r')
        ) {
            self.position += 1;
        }
    }

    fn parse_value(&mut self, depth: usize) -> Result<JsonValue, ParseError> {
        self.skip_whitespace();
        match self.bytes.get(self.position).copied() {
            Some(b'{') => self.parse_object(depth + 1),
            Some(b'[') => self.parse_array(depth + 1),
            Some(b'"') => {
                let (value, end) = scan_string(self.source, self.position)
                    .map_err(|error| self.string_error(error))?;
                self.position = end;
                Ok(JsonValue::String(value))
            }
            Some(b't') => self.parse_literal("true", JsonValue::Bool(true)),
            Some(b'f') => self.parse_literal("false", JsonValue::Bool(false)),
            Some(b'n') => self.parse_literal("null", JsonValue::Null),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            Some(_) => Err(self.error("expected a JSON value")),
            None => Err(self.error("unexpected end of input, expected a JSON value")),
        }
    }

    fn string_error(&self, error: StringError) -> ParseError {
        self.error_at(error.offset, ParseErrorKind::Syntax, error.message)
    }

    fn parse_literal(&mut self, literal: &str, value: JsonValue) -> Result<JsonValue, ParseError> {
        if self.bytes[self.position..].starts_with(literal.as_bytes()) {
            self.position += literal.len();
            Ok(value)
        } else {
            Err(self.error("invalid literal"))
        }
    }

    fn parse_number(&mut self) -> Result<JsonValue, ParseError> {
        let start = self.position;
        if self.bytes.get(self.position) == Some(&b'-') {
            self.position += 1;
        }
        match self.bytes.get(self.position).copied() {
            Some(b'0') => {
                self.position += 1;
                if matches!(self.bytes.get(self.position), Some(b'0'..=b'9')) {
                    return Err(self.error("leading zeros are not allowed in numbers"));
                }
            }
            Some(b'1'..=b'9') => {
                self.position += 1;
                while matches!(self.bytes.get(self.position), Some(b'0'..=b'9')) {
                    self.position += 1;
                }
            }
            _ => return Err(self.error("invalid number")),
        }
        if self.bytes.get(self.position) == Some(&b'.') {
            self.position += 1;
            if !matches!(self.bytes.get(self.position), Some(b'0'..=b'9')) {
                return Err(self.error("expected digits after decimal point"));
            }
            while matches!(self.bytes.get(self.position), Some(b'0'..=b'9')) {
                self.position += 1;
            }
        }
        if matches!(self.bytes.get(self.position), Some(b'e' | b'E')) {
            self.position += 1;
            if matches!(self.bytes.get(self.position), Some(b'+' | b'-')) {
                self.position += 1;
            }
            if !matches!(self.bytes.get(self.position), Some(b'0'..=b'9')) {
                return Err(self.error("expected digits in exponent"));
            }
            while matches!(self.bytes.get(self.position), Some(b'0'..=b'9')) {
                self.position += 1;
            }
        }
        Ok(JsonValue::Number(
            self.source[start..self.position].to_string(),
        ))
    }

    fn parse_array(&mut self, depth: usize) -> Result<JsonValue, ParseError> {
        let open = self.position;
        if depth > MAX_DEPTH {
            return Err(self.error_at(
                open,
                ParseErrorKind::Depth,
                format!("JSON nesting exceeds {MAX_DEPTH} levels"),
            ));
        }
        self.position += 1;
        self.skip_whitespace();
        let mut values = Vec::new();
        if self.bytes.get(self.position) == Some(&b']') {
            self.position += 1;
            return Ok(JsonValue::Array(values));
        }
        loop {
            values.push(self.parse_value(depth)?);
            self.skip_whitespace();
            match self.bytes.get(self.position).copied() {
                Some(b',') => {
                    self.position += 1;
                    self.skip_whitespace();
                }
                Some(b']') => {
                    self.position += 1;
                    return Ok(JsonValue::Array(values));
                }
                Some(_) => return Err(self.error("expected ',' or ']' in array")),
                None => return Err(self.error("unterminated array")),
            }
        }
    }

    fn parse_object(&mut self, depth: usize) -> Result<JsonValue, ParseError> {
        let open = self.position;
        if depth > MAX_DEPTH {
            return Err(self.error_at(
                open,
                ParseErrorKind::Depth,
                format!("JSON nesting exceeds {MAX_DEPTH} levels"),
            ));
        }
        self.position += 1;
        self.skip_whitespace();
        let mut members = IndexMap::new();
        if self.bytes.get(self.position) == Some(&b'}') {
            self.position += 1;
            return Ok(JsonValue::Object(members));
        }
        loop {
            self.skip_whitespace();
            let key_offset = self.position;
            let (key, end) = scan_string(self.source, self.position)
                .map_err(|error| self.string_error(error))?;
            self.position = end;
            if members.contains_key(&key) {
                return Err(self.error_at(
                    key_offset,
                    ParseErrorKind::DuplicateKey,
                    format!("duplicate object member {key:?}"),
                ));
            }
            self.skip_whitespace();
            if self.bytes.get(self.position) != Some(&b':') {
                return Err(self.error("expected ':' after object member name"));
            }
            self.position += 1;
            let value = self.parse_value(depth)?;
            members.insert(key, value);
            self.skip_whitespace();
            match self.bytes.get(self.position).copied() {
                Some(b',') => {
                    self.position += 1;
                    self.skip_whitespace();
                }
                Some(b'}') => {
                    self.position += 1;
                    return Ok(JsonValue::Object(members));
                }
                Some(_) => return Err(self.error("expected ',' or '}' in object")),
                None => return Err(self.error("unterminated object")),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(text: &str) -> JsonValue {
        parse_document(text.as_bytes()).expect("valid JSON")
    }

    fn error(text: &str) -> ParseError {
        parse_document(text.as_bytes()).expect_err("invalid JSON")
    }

    #[test]
    fn parses_every_json_type_and_preserves_member_order() {
        let value = parse(r#"{"z":1,"a":[true,false,null,"x"]}"#);
        let JsonValue::Object(members) = value else {
            panic!("expected object");
        };
        let keys: Vec<_> = members.keys().map(String::as_str).collect();
        assert_eq!(keys, ["z", "a"]);
        assert_eq!(
            members["a"],
            JsonValue::Array(vec![
                JsonValue::Bool(true),
                JsonValue::Bool(false),
                JsonValue::Null,
                JsonValue::String("x".to_string()),
            ])
        );
    }

    #[test]
    fn preserves_number_spelling() {
        for number in ["-0", "1.0", "1e+02", "123456789012345678901234567890"] {
            assert_eq!(parse(number), JsonValue::Number(number.to_string()));
        }
    }

    #[test]
    fn decodes_string_escapes_including_surrogate_pairs() {
        assert_eq!(
            parse(r#""a\n\t\"\\\/\b\f\r\u0061\ud83d\ude00""#),
            JsonValue::String("a\n\t\"\\/\u{0008}\u{000c}\ra😀".to_string())
        );
    }

    #[test]
    fn accepts_one_utf8_bom_and_surrounding_whitespace() {
        let input = b"\xef\xbb\xbf \r\n [1] \t";
        assert_eq!(
            parse_document(input).expect("valid"),
            JsonValue::Array(vec![JsonValue::Number("1".to_string())])
        );
        assert!(parse_document(b"\xef\xbb\xbf\xef\xbb\xbf{}").is_err());
    }

    #[test]
    fn rejects_non_json_extensions_and_trailing_content() {
        for text in [
            "// comment\n1",
            "[1,]",
            "{'a': 1}",
            "NaN",
            "Infinity",
            "1 2",
            "\"unterminated",
            "01",
            "1.",
            "1e",
            "tru",
        ] {
            assert!(
                parse_document(text.as_bytes()).is_err(),
                "accepted {text:?}"
            );
        }
    }

    #[test]
    fn rejects_bad_strings_and_surrogates() {
        for text in [
            r#""\x""#,
            r#""\u123""#,
            r#""\ud800""#,
            r#""\udc00""#,
            r#""\ud800\u0041""#,
            "\"line\nbreak\"",
        ] {
            assert!(
                parse_document(text.as_bytes()).is_err(),
                "accepted {text:?}"
            );
        }
    }

    #[test]
    fn duplicate_members_are_rejected() {
        let error = error(r#"{"x":1,"x":2}"#);
        assert_eq!(error.kind, ParseErrorKind::DuplicateKey);
    }

    #[test]
    fn invalid_utf8_is_an_encoding_error() {
        let error = parse_document(b"\"\xff\"").expect_err("invalid UTF-8");
        assert_eq!(error.kind, ParseErrorKind::Encoding);
        assert!(error.describe(b"\"\xff\"").contains("invalid UTF-8"));
    }

    #[test]
    fn nesting_limit_is_a_resource_error() {
        let allowed = format!("{}0{}", "[".repeat(MAX_DEPTH), "]".repeat(MAX_DEPTH));
        assert!(parse_document(allowed.as_bytes()).is_ok());
        let too_deep = format!(
            "{}0{}",
            "[".repeat(MAX_DEPTH + 1),
            "]".repeat(MAX_DEPTH + 1)
        );
        let error = parse_document(too_deep.as_bytes()).expect_err("too deep");
        assert_eq!(error.kind, ParseErrorKind::Depth);
    }

    #[test]
    fn errors_include_original_line_and_column() {
        let input = "{\n  \"a\": 1,\n  \"a\": 2\n}";
        let message = error(input).describe(input.as_bytes());
        assert!(message.starts_with("line 3, column 3:"), "{message}");
    }
}
