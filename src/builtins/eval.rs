use crate::builtins::registry::CommandInfo;
use crate::engine;
use crate::engine::state::{ExecutionResult, ShellState};
use crate::parser;

pub const COMMAND_INFO_EVAL: CommandInfo = CommandInfo {
    name: "sys.eval",
    description: "Construct command by concatenating arguments.",
    usage: "sys.eval [arg ...]\n\nConstructs a command by concatenating arguments together and then executes it.",
    run: eval_runner,
};

/// A shell fragment parsed through the same path used by `sys.eval`.
pub(crate) enum ParsedSource {
    Empty,
    Commands(Vec<crate::parser::CommandEntry>),
    Invalid,
}

pub(crate) fn parse_source(source: &str, state: &ShellState) -> ParsedSource {
    if let Some(entries) = parser::parse_pipeline(source, &state.variables) {
        ParsedSource::Commands(entries)
    } else if parser::is_blank_or_comment_only(source) {
        ParsedSource::Empty
    } else {
        ParsedSource::Invalid
    }
}

pub(crate) fn execute_source(source: &str, state: &mut ShellState) -> (ExecutionResult, i32) {
    match parse_source(source, state) {
        ParsedSource::Empty => (ExecutionResult::KeepRunning, 0),
        ParsedSource::Commands(entries) => engine::execute_list(entries, state),
        ParsedSource::Invalid => (ExecutionResult::KeepRunning, 2),
    }
}

pub fn eval_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    if args.is_empty() {
        return (ExecutionResult::KeepRunning, 0);
    }

    let command_str = args.join(" ");
    execute_source(&command_str, state)
}
