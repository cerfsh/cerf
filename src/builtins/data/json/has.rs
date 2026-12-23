use super::decode_document;
use super::error::Error;
use super::io::{read_input, write_output};
use super::path::{LookupError, lookup, parse_path};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "data.json.has",
    description: "Test whether a JSON document contains a value at a dot and bracket path.",
    usage: "data.json.has [--quiet] [--] PATH [FILE]\n\nRead one JSON document from FILE, or standard input when FILE is omitted\nor '-', and test whether PATH resolves. PATH uses dot and bracket\nsegments, for example 'a.b[0].c'. An empty PATH or '$' selects the\nwhole document and is always present.\n\nMissing values and traversal through a wrong container type are reported\nas false, not as errors.\n\nOptions:\n  --quiet   Print nothing; exit 0 when PATH is present and 4 when it is\n            absent\n\nWithout --quiet, prints true or false followed by a newline and exits 0\nfor either answer. Invalid input JSON exits 3, I/O failure exits 1, and\nusage errors exit 2.",
    run,
};

fn run(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    match execute(args) {
        Ok(code) => (ExecutionResult::KeepRunning, code),
        Err(error) => super::report(COMMAND_INFO.name, Err(error)),
    }
}

#[derive(Debug)]
struct Options<'a> {
    quiet: bool,
    path: &'a str,
    file: Option<&'a str>,
}

fn parse_args(args: &[String]) -> Result<Options<'_>, Error> {
    let mut quiet = false;
    let mut operands = Vec::new();
    let mut options = true;
    for argument in args {
        if options && argument == "--" {
            options = false;
        } else if options && argument == "--quiet" {
            quiet = true;
        } else if options && argument.starts_with('-') && argument != "-" {
            return Err(Error::usage(format!("unknown option: {argument}")));
        } else {
            options = false;
            operands.push(argument.as_str());
        }
    }

    let Some(path) = operands.first().copied() else {
        return Err(Error::usage("missing PATH"));
    };
    if operands.len() > 2 {
        return Err(Error::usage("expected PATH and at most one FILE"));
    }
    Ok(Options {
        quiet,
        path,
        file: operands.get(1).copied(),
    })
}

fn execute(args: &[String]) -> Result<i32, Error> {
    let options = parse_args(args)?;
    let path = parse_path(options.path).map_err(|error| {
        Error::usage(format!(
            "invalid path at offset {}: {}",
            error.offset, error.message
        ))
    })?;
    let input = read_input(options.file)?;
    let document = decode_document(&input)?;
    let present = match lookup(&document, &path) {
        Ok(_) => true,
        Err(LookupError::Missing { .. } | LookupError::WrongType { .. }) => false,
    };
    if options.quiet {
        return Ok(if present { 0 } else { 4 });
    }
    let output = if present {
        b"true\n".as_slice()
    } else {
        b"false\n"
    };
    write_output(output)?;
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn parses_options_only_before_operands() {
        let values = args(&["--quiet", "--", "-path", "-"]);
        let options = parse_args(&values).expect("valid arguments");
        assert!(options.quiet);
        assert_eq!(options.path, "-path");
        assert_eq!(options.file, Some("-"));

        let error = parse_args(&args(&["a.b", "one.json", "--quiet"])).expect_err("extra operand");
        assert_eq!(error.code(), 2);
    }

    #[test]
    fn validates_operand_counts_and_unknown_options() {
        for values in [
            &[][..],
            &["a.b", "one.json", "two.json"][..],
            &["--unknown", "a.b"][..],
        ] {
            let arguments = args(values);
            assert_eq!(parse_args(&arguments).expect_err("usage error").code(), 2);
        }
    }
}
