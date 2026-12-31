use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use std::io::Write;

pub const COMMAND_INFO_UMASK: CommandInfo = CommandInfo {
    name: "sys.umask",
    description: "Display or set file mode creation mask.",
    usage: "sys.umask [-p] [-S] [mode]\n\nDisplay or set file mode creation mask.",
    run: umask_runner,
};

pub fn umask_runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    #[cfg(unix)]
    {
        if args.is_empty() {
            let mask = unsafe { nix::libc::umask(0) };
            unsafe { nix::libc::umask(mask) };
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            match writeln!(out, "{:04o}", mask) {
                Ok(()) => (ExecutionResult::KeepRunning, 0),
                Err(error) => (
                    ExecutionResult::KeepRunning,
                    crate::shellio::stdout_exit_for("sys.umask", &error),
                ),
            }
        } else if let Ok(val) = u32::from_str_radix(&args[0], 8) {
            unsafe { nix::libc::umask(val as _) };
            (ExecutionResult::KeepRunning, 0)
        } else {
            errln!("cerf: umask: {}: octal number required", args[0]);
            (ExecutionResult::KeepRunning, 1)
        }
    }

    #[cfg(windows)]
    {
        if args.is_empty() {
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            if let Err(error) = writeln!(out, "0000") {
                return (
                    ExecutionResult::KeepRunning,
                    crate::shellio::stdout_exit_for("sys.umask", &error),
                );
            }
        }
        (ExecutionResult::KeepRunning, 0)
    }
}
