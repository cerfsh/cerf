use super::error::Error;
use super::format::compact;
use super::io::{read_input, write_output};
use super::model::JsonValue;
use super::parse::parse_document;
use super::path::{parse_path, set};
use super::{decode_document, report};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "data.json.set",
    description: "Change a value in a JSON document at a dot and bracket path.",
    usage: "data.json.set [--json] [--] PATH VALUE [FILE]\n\nRead one JSON document from FILE, or standard input when FILE is omitted\nor '-', set PATH to VALUE, and print the compact result followed by a\nnewline. PATH uses dot and bracket segments, for example 'a.b[0].c'.\nAn empty PATH or '$' replaces the whole document.\n\nOptions:\n  --json   Interpret VALUE as one JSON value (object, array, string,\n           number, boolean, or null) instead of inserting it as a string\n\nWithout --json, VALUE is inserted as an exact JSON string. Missing\nintermediate objects are created; missing array elements can only be\ncreated by appending at the end. Existing scalars are never replaced\nimplicitly to make a path fit.\n\nExit 0 on success, 4 when the path cannot be updated, 3 for invalid input\nJSON, 1 for I/O failure, and 2 for usage errors or invalid --json input.",
    run,
};

fn run(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO.name, execute(args))
}

#[derive(Debug)]
struct Options<'a> {
    json: bool,
    path: &'a str,
    value: &'a str,
    file: Option<&'a str>,
}

fn parse_args(args: &[String]) -> Result<Options<'_>, Error> {
    let mut json = false;
    let mut operands = Vec::new();
    let mut options = true;
    for argument in args {
        if options && argument == "--" {
            options = false;
        } else if options && argument == "--json" {
            json = true;
        } else if options && argument.starts_with('-') && argument != "-" {
            return Err(Error::usage(format!("unknown option: {argument}")));
        } else {
            options = false;
            operands.push(argument.as_str());
        }
    }

    let (Some(path), Some(value)) = (operands.first().copied(), operands.get(1).copied()) else {
        return Err(Error::usage("expected PATH and VALUE"));
    };
    if operands.len() > 3 {
        return Err(Error::usage("expected PATH, VALUE, and at most one FILE"));
    }
    Ok(Options {
        json,
        path,
        value,
        file: operands.get(2).copied(),
    })
}

fn parse_json_value(text: &str) -> Result<JsonValue, Error> {
    parse_document(text.as_bytes()).map_err(|error| {
        Error::usage(format!(
            "invalid JSON value for --json: {}",
            error.describe(text.as_bytes())
        ))
    })
}

pub(super) fn execute(args: &[String]) -> Result<(), Error> {
    let options = parse_args(args)?;
    let path = parse_path(options.path).map_err(|error| {
        Error::usage(format!(
            "invalid path at offset {}: {}",
            error.offset, error.message
        ))
    })?;
    let value = if options.json {
        parse_json_value(options.value)?
    } else {
        JsonValue::String(options.value.to_string())
    };

    let input = read_input(options.file)?;
    let mut document = decode_document(&input)?;
    set(&mut document, &path, value).map_err(|error| Error::path(error.message()))?;
    let mut output = compact(&document).into_bytes();
    output.push(b'\n');
    write_output(&output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn parses_value_operands_that_look_like_options() {
        let values = args(&["--json", "a.b", "--json", "file.json"]);
        let options = parse_args(&values).expect("valid arguments");
        assert!(options.json);
        assert_eq!(options.path, "a.b");
        assert_eq!(options.value, "--json");
        assert_eq!(options.file, Some("file.json"));

        let values = args(&["--", "-key", "value"]);
        let options = parse_args(&values).expect("valid arguments");
        assert_eq!(options.path, "-key");
        assert!(!options.json);
    }

    #[test]
    fn validates_operand_counts() {
        for values in [
            &[][..],
            &["a.b"][..],
            &["a.b", "x", "one.json", "two.json"][..],
            &["--unknown", "a.b", "x"][..],
        ] {
            let arguments = args(values);
            assert_eq!(parse_args(&arguments).expect_err("usage error").code(), 2);
        }
    }

    #[test]
    fn inline_json_must_be_exactly_one_value() {
        assert!(parse_json_value(r#"{"a":true}"#).is_ok());
        assert!(parse_json_value("true false").is_err());
    }
}
