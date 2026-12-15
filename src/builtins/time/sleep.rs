use super::duration;
use super::usage_error;
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use std::io::Write as _;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "time.sleep",
    description: "Pause for a specified duration.",
    usage: "time.sleep DURATION...\n\nPause for the combined duration of the arguments. Each duration is a\nnumber with an optional unit: ms (milliseconds), s (seconds, the\ndefault), or m (minutes). Fractions are allowed, and multiple\narguments are added together. Durations longer than 49 days are\nrejected.\n\nExamples:\n  time.sleep 250ms\n  time.sleep 1s 500ms",
    run: runner,
};

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    let sleep_for = match duration::parse_args(args) {
        Ok(duration) => duration,
        Err(message) => return usage_error(COMMAND_INFO.name, message),
    };

    let _ = std::io::stdout().flush();
    std::thread::sleep(sleep_for);
    (ExecutionResult::KeepRunning, 0)
}
