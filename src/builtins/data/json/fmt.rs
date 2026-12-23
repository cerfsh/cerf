use super::error::Error;
use super::format::{compact, pretty, sort_keys};
use super::io::{read_input, write_output};
use super::{decode_document, report};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "data.json.fmt",
    description: "Pretty-print, minify, or sort the keys of a JSON document.",
    usage: "data.json.fmt [--minify] [--sort-keys] [--] [FILE]\n\nRead one JSON document from FILE, or standard input when FILE is omitted\nor '-', and print it followed by a newline. Pretty-printing with two-space\nindentation is the default. Member order and number spelling are otherwise\npreserved.\n\nOptions:\n  --minify      Remove insignificant whitespace\n  --sort-keys   Recursively sort object members by Unicode code point;\n                may be combined with --minify\n\nExit 0 on success, 3 for invalid input JSON, 1 for I/O or nesting-limit\nfailure, and 2 for usage errors.",
    run,
};

fn run(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO.name, execute(args))
}

#[derive(Debug)]
struct Options<'a> {
    minify: bool,
    sort_keys: bool,
    file: Option<&'a str>,
}

fn parse_args(args: &[String]) -> Result<Options<'_>, Error> {
    let mut minify = false;
    let mut sort = false;
    let mut operands = Vec::new();
    let mut options = true;
    for argument in args {
        if options && argument == "--" {
            options = false;
        } else if options && argument == "--minify" {
            minify = true;
        } else if options && argument == "--sort-keys" {
            sort = true;
        } else if options && argument.starts_with('-') && argument != "-" {
            return Err(Error::usage(format!("unknown option: {argument}")));
        } else {
            options = false;
            operands.push(argument.as_str());
        }
    }
    if operands.len() > 1 {
        return Err(Error::usage("expected at most one FILE"));
    }
    Ok(Options {
        minify,
        sort_keys: sort,
        file: operands.first().copied(),
    })
}

pub(super) fn execute(args: &[String]) -> Result<(), Error> {
    let options = parse_args(args)?;
    let input = read_input(options.file)?;
    let mut document = decode_document(&input)?;
    if options.sort_keys {
        sort_keys(&mut document);
    }
    let rendered = if options.minify {
        compact(&document)
    } else {
        pretty(&document)
    };
    let mut output = rendered.into_bytes();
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
    fn recognizes_both_format_switches_before_a_file() {
        let values = args(&["--minify", "--sort-keys", "data.json"]);
        let options = parse_args(&values).expect("valid arguments");
        assert!(options.minify);
        assert!(options.sort_keys);
        assert_eq!(options.file, Some("data.json"));

        assert_eq!(
            parse_args(&args(&["one.json", "--minify"]))
                .expect_err("extra operand")
                .code(),
            2
        );
    }
}
