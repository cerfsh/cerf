use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use std::io::Write;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "sys.history",
    description: "Display the history list with line numbers.",
    usage: "sys.history\n\nDisplay the history list with line numbers. Lines listed with a `*` have been modified.",
    run: history_runner,
};

// We will use standard stdout redirect logic in execution.rs later, but for now we'll match history's previous custom signature minimally
pub fn history_runner(_args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    let code = run(state, None); // Redirs will be handled automatically later
    (ExecutionResult::KeepRunning, code)
}
/// Run the `history` builtin.
///
/// Prints all recorded history entries, numbered starting from 1.
pub fn run(state: &ShellState, stdout_redirect: Option<std::fs::File>) -> i32 {
    let entries = &state.history;
    let result = match stdout_redirect {
        Some(mut f) => write_entries(&mut f, entries),
        None => {
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            write_entries(&mut out, entries)
        }
    };
    match result {
        Ok(()) => 0,
        Err(error) => crate::shellio::stdout_exit_for("sys.history", &error),
    }
}

fn write_entries(out: &mut impl Write, entries: &[String]) -> std::io::Result<()> {
    for (i, entry) in entries.iter().enumerate() {
        writeln!(out, "  {}  {}", i + 1, entry)?;
    }
    out.flush()
}
