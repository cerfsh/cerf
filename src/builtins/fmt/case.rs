use crate::builtins::fmt::util;
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.case",
    description: "Convert strings between naming and letter cases.",
    usage: "fmt.case STYLE [STRING...]\n\nConvert each input to STYLE, one of: lower, upper, title, snake,\nkebab, camel, pascal, constant, or dot. With no STRING, read standard\ninput line by line.",
    run: runner,
};

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(
        COMMAND_INFO.name,
        crate::builtins::str::case::convert_args(args),
    )
}
