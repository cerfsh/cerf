use super::decode_document;
use super::error::Error;
use super::format::compact;
use super::io::{read_source, write_output};
use super::merge::merge;
use super::parse::MAX_DEPTH;
use super::report;
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "data.json.merge",
    description: "Merge JSON documents from left to right using JSON Merge Patch.",
    usage: "data.json.merge [--] BASE OVERLAY [OVERLAY...]\n\nRead two or more JSON documents and merge them from left to right using
RFC 7396 JSON Merge Patch semantics, then print the compact result followed
by a newline. Each operand is a file; '-' reads standard input and may be
used only once.\n\nObjects merge recursively. A null member in an object overlay
removes that member from the result. Arrays and non-object values replace
the previous value, including at the document root.\n\nExit 0 on success, 3 for invalid input JSON, 1 for I/O or nesting-limit
failure, and 2 for usage errors.",
    run,
};

fn run(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO.name, execute(args))
}

fn parse_args(args: &[String]) -> Result<Vec<&str>, Error> {
    let mut operands = Vec::new();
    let mut options = true;
    for argument in args {
        if options && argument == "--" {
            options = false;
        } else if options && argument.starts_with('-') && argument != "-" {
            return Err(Error::usage(format!("unknown option: {argument}")));
        } else {
            options = false;
            operands.push(argument.as_str());
        }
    }

    if operands.len() < 2 {
        return Err(Error::usage("expected BASE and at least one OVERLAY"));
    }
    if operands.iter().filter(|source| **source == "-").count() > 1 {
        return Err(Error::usage("standard input '-' may be used only once"));
    }
    Ok(operands)
}

fn layer_name(source: &str) -> String {
    if source == "-" {
        "standard input".to_string()
    } else {
        format!("layer {source:?}")
    }
}

fn decode_layer(bytes: &[u8], source: &str) -> Result<super::JsonValue, Error> {
    decode_document(bytes).map_err(|error| error.context(layer_name(source)))
}

pub(super) fn execute(args: &[String]) -> Result<(), Error> {
    let sources = parse_args(args)?;
    let first = sources[0];
    let mut document = decode_layer(&read_source(first)?, first)?;

    for &source in &sources[1..] {
        let layer = decode_layer(&read_source(source)?, source)?;
        merge(&mut document, layer).map_err(|error| {
            Error::resource(format!(
                "merging {} would create nesting depth {}, exceeding the limit of {MAX_DEPTH} levels",
                layer_name(source),
                error.depth
            ))
        })?;
    }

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
    fn accepts_files_and_one_stdin_layer() {
        let values = args(&["--", "-file", "-", "override.json"]);
        assert_eq!(
            parse_args(&values).expect("valid arguments"),
            ["-file", "-", "override.json"]
        );
    }

    #[test]
    fn requires_layers_and_at_most_one_stdin() {
        for values in [
            &[][..],
            &["base.json"][..],
            &["-", "-"][..],
            &["--unknown", "base.json", "local.json"][..],
        ] {
            let arguments = args(values);
            assert_eq!(parse_args(&arguments).expect_err("usage error").code(), 2);
        }
    }
}
