use super::model::JsonValue;
use std::fmt::Write as _;

pub fn compact(value: &JsonValue) -> String {
    let mut output = String::new();
    write_compact(value, &mut output);
    output
}

pub fn pretty(value: &JsonValue) -> String {
    let mut output = String::new();
    write_pretty(value, &mut output, 0);
    output
}

pub fn sort_keys(value: &mut JsonValue) {
    match value {
        JsonValue::Array(values) => {
            for value in values {
                sort_keys(value);
            }
        }
        JsonValue::Object(members) => {
            for value in members.values_mut() {
                sort_keys(value);
            }
            members.sort_keys();
        }
        JsonValue::Null | JsonValue::Bool(_) | JsonValue::Number(_) | JsonValue::String(_) => {}
    }
}

fn write_pretty(value: &JsonValue, output: &mut String, depth: usize) {
    match value {
        JsonValue::Array(values) if !values.is_empty() => {
            output.push_str("[\n");
            for (position, value) in values.iter().enumerate() {
                write_indent(output, depth + 1);
                write_pretty(value, output, depth + 1);
                if position + 1 < values.len() {
                    output.push(',');
                }
                output.push('\n');
            }
            write_indent(output, depth);
            output.push(']');
        }
        JsonValue::Object(members) if !members.is_empty() => {
            output.push_str("{\n");
            for (position, (key, value)) in members.iter().enumerate() {
                write_indent(output, depth + 1);
                write_string(key, output);
                output.push_str(": ");
                write_pretty(value, output, depth + 1);
                if position + 1 < members.len() {
                    output.push(',');
                }
                output.push('\n');
            }
            write_indent(output, depth);
            output.push('}');
        }
        _ => write_compact(value, output),
    }
}

fn write_indent(output: &mut String, depth: usize) {
    const MAX_INDENT_DEPTH: usize = 16;
    for _ in 0..depth.min(MAX_INDENT_DEPTH) {
        output.push_str("  ");
    }
}

fn write_compact(value: &JsonValue, output: &mut String) {
    match value {
        JsonValue::Null => output.push_str("null"),
        JsonValue::Bool(true) => output.push_str("true"),
        JsonValue::Bool(false) => output.push_str("false"),
        JsonValue::Number(number) => output.push_str(number),
        JsonValue::String(string) => write_string(string, output),
        JsonValue::Array(values) => {
            output.push('[');
            for (position, value) in values.iter().enumerate() {
                if position > 0 {
                    output.push(',');
                }
                write_compact(value, output);
            }
            output.push(']');
        }
        JsonValue::Object(members) => {
            output.push('{');
            for (position, (key, value)) in members.iter().enumerate() {
                if position > 0 {
                    output.push(',');
                }
                write_string(key, output);
                output.push(':');
                write_compact(value, output);
            }
            output.push('}');
        }
    }
}

fn write_string(value: &str, output: &mut String) {
    output.push('"');
    for character in value.chars() {
        match character {
            '"' => output.push_str("\\\""),
            '\\' => output.push_str("\\\\"),
            '\u{0008}' => output.push_str("\\b"),
            '\u{000c}' => output.push_str("\\f"),
            '\n' => output.push_str("\\n"),
            '\r' => output.push_str("\\r"),
            '\t' => output.push_str("\\t"),
            '\u{0000}'..='\u{001f}' => {
                write!(output, "\\u{:04x}", u32::from(character)).expect("writing to String");
            }
            _ => output.push(character),
        }
    }
    output.push('"');
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtins::data::json::parse::parse_document;

    fn render(text: &str) -> String {
        compact(&parse_document(text.as_bytes()).expect("valid JSON"))
    }

    #[test]
    fn compact_output_has_no_insignificant_whitespace() {
        assert_eq!(
            render(" { \"a\" : [ 1 , true , null ] , \"b\" : { } } "),
            r#"{"a":[1,true,null],"b":{}}"#
        );
    }

    #[test]
    fn strings_are_escaped_without_rewriting_unicode() {
        assert_eq!(
            render(r#""a\n\t\u0000é😀\"/\\""#),
            "\"a\\n\\t\\u0000é😀\\\"/\\\\\""
        );
    }

    #[test]
    fn number_spelling_is_not_normalized() {
        assert_eq!(render("[1.0,1e+02,-0]"), "[1.0,1e+02,-0]");
    }

    #[test]
    fn pretty_output_uses_two_spaces_and_keeps_empty_containers_compact() {
        assert_eq!(
            pretty(&parse_document(br#"{"a":[1,{}],"b":[]}"#).expect("valid")),
            "{\n  \"a\": [\n    1,\n    {}\n  ],\n  \"b\": []\n}"
        );
        assert_eq!(pretty(&parse_document(b"[]").expect("valid")), "[]");
    }

    #[test]
    fn pretty_indentation_is_capped_for_deep_documents() {
        let mut document = JsonValue::Null;
        for _ in 0..40 {
            document = JsonValue::Array(vec![document]);
        }
        let rendered = pretty(&document);
        let max_indent = rendered
            .lines()
            .map(|line| line.len() - line.trim_start().len())
            .max()
            .expect("rendered output has lines");
        assert_eq!(max_indent, 32);
    }

    #[test]
    fn sorting_is_recursive_and_does_not_reorder_arrays() {
        let mut value =
            parse_document(br#"{"z":[{"b":1,"a":2}],"a":{"d":3,"c":4}}"#).expect("valid");
        sort_keys(&mut value);
        assert_eq!(
            compact(&value),
            r#"{"a":{"c":4,"d":3},"z":[{"a":2,"b":1}]}"#
        );
        assert_eq!(render(r#"{"é":1,"z":2,"a":3}"#), r#"{"é":1,"z":2,"a":3}"#);
        sort_keys(&mut value);
        assert_eq!(
            compact(&value),
            r#"{"a":{"c":4,"d":3},"z":[{"a":2,"b":1}]}"#
        );
    }
}
