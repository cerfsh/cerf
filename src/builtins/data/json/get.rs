use super::error::Error;
use super::format::compact;
use super::io::{read_input, write_output};
use super::model::JsonValue;
use super::path::{LookupError, lookup, parse_path};
use super::{decode_document, report};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "data.json.get",
    description: "Extract a value from a JSON document using a dot and bracket path.",
    usage: "data.json.get [--raw] [--default VALUE] [--] PATH [FILE]\n\nRead one JSON document from FILE, or standard input when FILE is omitted\nor '-', and print the value at PATH. PATH uses dot and bracket segments,\nfor example 'a.b[0].c' or '[\"key.with.dots\"]'. An empty PATH or '$'\nselects the whole document.\n\nOptions:\n  --raw             Print strings without their surrounding quotes; other\n                    values are still printed as compact JSON\n  --default VALUE   Print VALUE, followed by a newline, when the path is\n                    absent. VALUE is literal text, not JSON. Traversal\n                    through a scalar is an error rather than an absent path.\n\nOutput is compact JSON followed by a newline. Exit 0 on success, 4 when\nthe path is absent without a default or has the wrong container type,\n3 for invalid input JSON, 1 for I/O failure, and 2 for usage errors.",
    run,
};

fn run(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO.name, execute(args))
}

#[derive(Debug)]
struct Options<'a> {
    raw: bool,
    default: Option<&'a str>,
    path: &'a str,
    file: Option<&'a str>,
}

fn parse_args(args: &[String]) -> Result<Options<'_>, Error> {
    let mut raw = false;
    let mut default = None;
    let mut operands = Vec::new();
    let mut options = true;
    let mut index = 0;
    while index < args.len() {
        let argument = args[index].as_str();
        if options && argument == "--" {
            options = false;
            index += 1;
        } else if options && argument == "--raw" {
            raw = true;
            index += 1;
        } else if options && argument == "--default" {
            if default.is_some() {
                return Err(Error::usage("--default may be specified only once"));
            }
            let Some(value) = args.get(index + 1) else {
                return Err(Error::usage("--default requires a VALUE"));
            };
            default = Some(value.as_str());
            index += 2;
        } else if options && argument.starts_with('-') && argument != "-" {
            return Err(Error::usage(format!("unknown option: {argument}")));
        } else {
            options = false;
            operands.push(argument);
            index += 1;
        }
    }

    let Some(path) = operands.first().copied() else {
        return Err(Error::usage("missing PATH"));
    };
    if operands.len() > 2 {
        return Err(Error::usage("expected PATH and at most one FILE"));
    }
    Ok(Options {
        raw,
        default,
        path,
        file: operands.get(1).copied(),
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
    let input = read_input(options.file)?;
    let document = decode_document(&input)?;
    let value = match lookup(&document, &path) {
        Ok(value) => value,
        Err(LookupError::Missing { .. }) if options.default.is_some() => {
            let mut output = options.default.expect("checked").as_bytes().to_vec();
            output.push(b'\n');
            return write_output(&output);
        }
        Err(error) => return Err(Error::path(error.message())),
    };

    let mut output = Vec::new();
    match (options.raw, value) {
        (true, JsonValue::String(string)) => output.extend_from_slice(string.as_bytes()),
        _ => output.extend_from_slice(compact(value).as_bytes()),
    }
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
    fn parses_options_only_before_operands() {
        let values = args(&["--raw", "--default", "-x", "--", "-path", "-"]);
        let options = parse_args(&values).expect("valid arguments");
        assert!(options.raw);
        assert_eq!(options.default, Some("-x"));
        assert_eq!(options.path, "-path");
        assert_eq!(options.file, Some("-"));

        let error = parse_args(&args(&["a.b", "one.json", "--raw"])).expect_err("extra operand");
        assert_eq!(error.code(), 2);
    }

    #[test]
    fn validates_operand_counts_and_missing_option_values() {
        for values in [
            &[][..],
            &["--default"][..],
            &["--default", "x", "--default", "y", "a.b"][..],
            &["a.b", "one.json", "two.json"][..],
            &["--unknown", "a.b"][..],
        ] {
            let arguments = args(values);
            assert_eq!(parse_args(&arguments).expect_err("usage error").code(), 2);
        }
    }
}
