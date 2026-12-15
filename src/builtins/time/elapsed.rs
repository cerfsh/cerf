use super::usage_error;
use crate::builtins::eval::{self, ParsedSource};
use crate::builtins::registry::CommandInfo;
use crate::engine;
use crate::engine::state::{ExecutionResult, ShellState};
use std::io::Write as _;
use std::time::{Duration, Instant};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "time.elapsed",
    description: "Measure the execution time of shell code.",
    usage: "time.elapsed CODE...\n\nExecute CODE in the current shell and print its wall-clock execution time\nto standard error. CODE arguments are joined with spaces and parsed like\nsys.eval, so quote command separators:\n  time.elapsed 'io.echo start; time.sleep 100ms; io.echo done'\n\nThe measured code's standard output and exit status are preserved, and state\nchanges remain in the current shell. Background jobs are not awaited.",
    run: runner,
};

pub fn runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    if args.is_empty() {
        return usage_error(COMMAND_INFO.name, "missing CODE");
    }

    let source = args.join(" ");
    let parsed = match eval::parse_source(&source, state) {
        ParsedSource::Invalid => return (ExecutionResult::KeepRunning, 2),
        parsed => parsed,
    };

    let started = Instant::now();
    let (result, code) = match parsed {
        ParsedSource::Empty => (ExecutionResult::KeepRunning, 0),
        ParsedSource::Commands(entries) => engine::execute_list(entries, state),
        ParsedSource::Invalid => (ExecutionResult::KeepRunning, 2),
    };
    let elapsed = started.elapsed();
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{}", format_elapsed(elapsed));
    (result, code)
}

fn format_elapsed(elapsed: Duration) -> String {
    format!(
        "elapsed: {}.{:06}s",
        elapsed.as_secs(),
        elapsed.subsec_micros()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_elapsed_time_with_microsecond_precision() {
        assert_eq!(
            format_elapsed(Duration::from_micros(52_134)),
            "elapsed: 0.052134s"
        );
        assert_eq!(
            format_elapsed(Duration::from_millis(1500)),
            "elapsed: 1.500000s"
        );
        assert_eq!(format_elapsed(Duration::ZERO), "elapsed: 0.000000s");
    }
}
