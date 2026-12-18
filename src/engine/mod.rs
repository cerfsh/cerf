mod alias;
mod execution;
mod expand;
mod glob;
pub mod job_control;
pub mod path;
mod redirect;
mod script;
pub mod state;

// Re-export the public API so that external code (`main.rs`, `builtins/`)
// can continue to use `engine::ShellState`, `engine::ExecutionResult`, etc.
pub use execution::execute_list;
pub(crate) use execution::{capture_prompt, execute_external, execute_isolated};
pub use path::{expand_home, find_executable};
pub use state::{ExecutionResult, JobState, ShellState};
