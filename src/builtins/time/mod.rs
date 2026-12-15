pub mod duration;
pub mod elapsed;
pub mod now;
pub mod sleep;

use crate::engine::state::ExecutionResult;
use std::io::Write as _;

/// Print a `time.*` usage error and return status 2.
pub(crate) fn usage_error(command: &str, message: impl AsRef<str>) -> (ExecutionResult, i32) {
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "cerf: {}: {}", command, message.as_ref());
    (ExecutionResult::KeepRunning, 2)
}
