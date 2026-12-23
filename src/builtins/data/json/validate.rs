use super::decode_document;
use super::error::Error;
use super::io::read_input;
use super::report;
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "data.json.validate",
    description: "Check that a file or standard input contains one valid JSON document.",
    usage: "data.json.validate [FILE]\n\nRead FILE, or standard input when FILE is omitted or '-', and validate\none JSON value. Nothing is printed. Exit 0 when the document is valid,\n3 when it is invalid or has duplicate object members, 1 for an I/O or\nnesting-limit failure, and 2 for a usage error.",
    run,
};

fn run(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO.name, execute(args))
}

pub(super) fn execute(args: &[String]) -> Result<(), Error> {
    let file = parse_args(args)?;
    let input = read_input(file)?;
    decode_document(&input)?;
    Ok(())
}

fn parse_args(args: &[String]) -> Result<Option<&str>, Error> {
    let mut options = true;
    let mut operands = Vec::new();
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
    if operands.len() > 1 {
        return Err(Error::usage("expected at most one FILE"));
    }
    Ok(operands.first().copied())
}
