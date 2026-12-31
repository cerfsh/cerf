//! Fallible stdout and stderr writes.
//!
//! Rust's `println!`/`eprintln!` panic as soon as the underlying write fails
//! (broken pipe, full device, closed descriptor). A shell must report the
//! failure and keep running instead of aborting the whole script: release
//! builds compile with `panic = "abort"`, so such a panic becomes SIGABRT.

use std::io::Write;

/// Print a diagnostic to stderr. A diagnostic that cannot be written (for
/// example a broken pipe on stderr) is dropped silently: reporting it would
/// need stderr itself, and panicking would take the shell down.
macro_rules! errln {
    ($($t:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stderr().lock(), $($t)*);
    }};
}

/// Print a job-control notification to stdout, ignoring write failures: the
/// notification is bookkeeping, never command output, and must not fail the
/// command it reports on.
macro_rules! noteln {
    ($($t:tt)*) => {{
        use std::io::Write;
        let _ = writeln!(std::io::stdout().lock(), $($t)*);
    }};
}

/// Exit status for a failed stdout write of command `name`.
///
/// A closed downstream pipe is an ordinary way for a consumer to stop reading;
/// the shell treats it as success, matching the converted `net.*` builtins. Any
/// other failure is reported as `cerf: NAME: write error: ...` and exits 1 so
/// the script can react to it.
pub fn stdout_exit_for(name: &str, error: &std::io::Error) -> i32 {
    if error.kind() == std::io::ErrorKind::BrokenPipe {
        return 0;
    }
    errln!("cerf: {}: write error: {}", name, error);
    1
}

/// Write every line to stdout, stopping at the first failure.
///
/// Returns the exit status the command should report: 0 on success (or a
/// closed pipe), 1 with a diagnostic otherwise.
pub fn write_lines<T: std::fmt::Display>(name: &str, lines: &[T]) -> i32 {
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let result: Result<(), std::io::Error> = (|| {
        for line in lines {
            writeln!(out, "{}", line)?;
        }
        out.flush()
    })();
    match result {
        Ok(()) => 0,
        Err(error) => stdout_exit_for(name, &error),
    }
}
