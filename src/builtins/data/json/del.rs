use super::error::Error;
use super::format::compact;
use super::io::{read_input, write_output};
use super::path::{DeleteError, delete, parse_path};
use super::{decode_document, report};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "data.json.del",
    description: "Delete a value from a JSON document at a dot and bracket path.",
    usage: "data.json.del [--ignore-missing] [--] PATH [FILE]\n\nRead one JSON document from FILE, or standard input when FILE is omitted\nor '-', delete the value at PATH, and print the compact result followed by\na newline. PATH uses dot and bracket segments, for example 'a.b[0].c'.\n\nDeleting an object member preserves the order of the remaining members.\nDeleting an array element shifts later elements down. Missing intermediate\nvalues and wrong container types are errors. The document root cannot be\ndeleted.\n\nOptions:\n  --ignore-missing   Succeed without changing the document when only the\n                     final value is absent; wrong container types are still\n                     errors\n\nExit 0 on success, 4 when the path cannot be deleted, 3 for invalid input\nJSON, 1 for I/O failure, and 2 for usage errors.",
    run,
};

fn run(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO.name, execute(args))
}

#[derive(Debug)]
struct Options<'a> {
    ignore_missing: bool,
    path: &'a str,
    file: Option<&'a str>,
}

fn parse_args(args: &[String]) -> Result<Options<'_>, Error> {
    let mut ignore_missing = false;
    let mut operands = Vec::new();
    let mut options = true;
    for argument in args {
        if options && argument == "--" {
            options = false;
        } else if options && argument == "--ignore-missing" {
            ignore_missing = true;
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
        ignore_missing,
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
    let mut document = decode_document(&input)?;
    if let Err(error) = delete(&mut document, &path) {
        let ignored = options.ignore_missing
            && matches!(
                error,
                DeleteError::Missing { segment } if segment + 1 == path.len()
            );
        if !ignored {
            return Err(Error::path(error.message()));
        }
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
    fn parses_options_only_before_operands() {
        let values = args(&["--ignore-missing", "--", "-path", "-"]);
        let options = parse_args(&values).expect("valid arguments");
        assert!(options.ignore_missing);
        assert_eq!(options.path, "-path");
        assert_eq!(options.file, Some("-"));

        let error =
            parse_args(&args(&["a.b", "one.json", "--ignore-missing"])).expect_err("extra operand");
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
