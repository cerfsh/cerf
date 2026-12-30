use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use std::io::Write;

pub const COMMAND_INFO_ULIMIT: CommandInfo = CommandInfo {
    name: "sys.ulimit",
    description: "Modify shell resource limits.",
    usage: "sys.ulimit [-SHabcdefiklmnpqrstuvxPT] [limit]\n\nModify shell resource limits. (Stub functionality)",
    run: ulimit_runner,
};

pub fn ulimit_runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    if !args.is_empty() && (args[0] == "-a" || args[0] == "-aH" || args[0] == "-aS") {
        let lines: Vec<String> = vec![
            "core file size          (blocks, -c) 0".to_string(),
            "data seg size           (kbytes, -d) unlimited".to_string(),
            "scheduling priority             (-e) 0".to_string(),
            "file size               (blocks, -f) unlimited".to_string(),
            "pending signals                 (-i) 0".to_string(),
            "max locked memory       (kbytes, -l) unlimited".to_string(),
            "max memory size         (kbytes, -m) unlimited".to_string(),
            "open files                      (-n) 1024".to_string(),
            "pipe size            (512 bytes, -p) 8".to_string(),
            "POSIX message queues     (bytes, -q) 819200".to_string(),
            "real-time priority              (-r) 0".to_string(),
            "stack size              (kbytes, -s) 8192".to_string(),
            "cpu time               (seconds, -t) unlimited".to_string(),
            "max user processes              (-u) unlimited".to_string(),
            "virtual memory          (kbytes, -v) unlimited".to_string(),
            "file locks                      (-x) unlimited".to_string(),
        ];
        return (
            ExecutionResult::KeepRunning,
            crate::shellio::write_lines("sys.ulimit", &lines),
        );
    }

    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    match writeln!(out, "unlimited") {
        Ok(()) => (ExecutionResult::KeepRunning, 0),
        Err(error) => (
            ExecutionResult::KeepRunning,
            crate::shellio::stdout_exit_for("sys.ulimit", &error),
        ),
    }
}
