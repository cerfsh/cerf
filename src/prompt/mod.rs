mod render;

use std::time::Instant;

use crate::builtins::eval::execute_source;
use crate::engine::state::{ExecutionResult, ShellState, VarValue, Variable};

pub(crate) use render::RenderedPrompt;

#[derive(Clone, Copy)]
pub(crate) enum PromptKind {
    Primary,
    Continuation,
}

/// Interactive-only state. Child snapshots inherit the published variables,
/// while hooks and timing belong to the REPL rather than recursive execution.
#[derive(Default)]
pub(crate) struct PromptEngine {
    command_number: u64,
    duration_ms: u128,
    last_command: String,
}

impl PromptEngine {
    pub(crate) fn prepare(
        &self,
        kind: PromptKind,
        state: &mut ShellState,
    ) -> Result<RenderedPrompt, i32> {
        self.publish_context(state);
        if matches!(kind, PromptKind::Primary) {
            self.run_hook("PROMPT_COMMAND", state)?;
        }
        self.publish_context(state);
        let (name, default) = match kind {
            PromptKind::Primary => ("PS1", "\\u@\\h:\\w\\$ "),
            PromptKind::Continuation => ("PS2", "> "),
        };
        let template = state
            .get_var_string(name)
            .unwrap_or_else(|| default.to_string());
        Ok(render::render(&template, state))
    }

    pub(crate) fn begin_command(
        &mut self,
        input: &str,
        state: &mut ShellState,
    ) -> Result<Instant, i32> {
        self.command_number += 1;
        self.last_command = input.to_string();
        self.publish_context(state);
        self.run_hook("CERF_PREEXEC", state)?;
        Ok(Instant::now())
    }

    pub(crate) fn finish_command(
        &mut self,
        started: Instant,
        status: i32,
        state: &mut ShellState,
    ) -> Result<(), i32> {
        self.duration_ms = started.elapsed().as_millis();
        state.last_status = status;
        self.publish_context(state);
        self.run_hook("CERF_POSTEXEC", state)
    }

    fn publish_context(&self, state: &mut ShellState) {
        let jobs = state.jobs.values().filter(|job| !job.is_done()).count();
        for (name, value) in [
            ("CERF_STATUS", state.last_status.to_string()),
            ("CERF_CMD_DURATION", self.duration_ms.to_string()),
            ("CERF_JOBS", jobs.to_string()),
            ("CERF_LAST_COMMAND", self.last_command.clone()),
            ("CERF_COMMAND_NUMBER", self.command_number.to_string()),
        ] {
            // No process-environment writes: substitutions inherit these through
            // a snapshot, and external renderers can receive them as arguments.
            state.set_var(name, Variable::new_string(value));
        }
    }

    fn run_hook(&self, name: &str, state: &mut ShellState) -> Result<(), i32> {
        let commands = match state.get_var(name).map(|variable| &variable.value) {
            Some(VarValue::String(command)) => vec![command.clone()],
            Some(VarValue::Array(commands)) => commands.clone(),
            None => return Ok(()),
        };
        let status = state.last_status;
        let substitution_status = state.last_substitution_status;
        let mut exit = None;
        for command in commands {
            if command.trim().is_empty() {
                continue;
            }
            // Every hook entry sees the command's status, including when an
            // earlier hook failed. Intentional shell-state changes persist.
            state.last_status = status;
            self.publish_context(state);
            let (result, code) = execute_source(&command, state);
            match result {
                ExecutionResult::Exit => {
                    exit = Some(code);
                    break;
                }
                ExecutionResult::Break | ExecutionResult::Continue => {
                    eprintln!("cerf: {name}: loop control outside a hook loop");
                }
                ExecutionResult::KeepRunning if code != 0 => {
                    eprintln!("cerf: {name}: hook exited with status {code}");
                }
                ExecutionResult::KeepRunning => {}
            }
        }
        state.last_status = status;
        state.last_substitution_status = substitution_status;
        self.publish_context(state);
        match exit {
            Some(code) => Err(code),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustyline::Prompt;

    fn set(state: &mut ShellState, name: &str, value: &str) {
        state.set_var(name, Variable::new_string(value.to_string()));
    }

    #[test]
    fn prompt_hooks_preserve_status_and_mutate_current_shell() {
        let mut state = ShellState::new();
        state.last_status = 7;
        state.last_substitution_status = Some(11);
        set(&mut state, "PS1", "$X:$?:$CERF_STATUS> ");
        set(&mut state, "PROMPT_COMMAND", "X=changed; test.false");
        let prompt = PromptEngine::default()
            .prepare(PromptKind::Primary, &mut state)
            .expect("prepare prompt");
        assert_eq!(prompt.raw(), "changed:7:7> ");
        assert_eq!(state.last_status, 7);
        assert_eq!(state.last_substitution_status, Some(11));
    }

    #[test]
    fn continuation_does_not_run_prompt_hook_and_empty_prompts_stay_empty() {
        let mut state = ShellState::new();
        set(&mut state, "PROMPT_COMMAND", "X=changed");
        set(&mut state, "PS2", "");
        let prompt = PromptEngine::default()
            .prepare(PromptKind::Continuation, &mut state)
            .expect("prepare continuation");
        assert_eq!(prompt.raw(), "");
        assert!(state.get_var("X").is_none());
    }

    #[test]
    fn hooks_can_request_an_explicit_shell_exit() {
        let mut state = ShellState::new();
        state.last_status = 7;
        set(&mut state, "PROMPT_COMMAND", "sys.exit 9");
        assert!(matches!(
            PromptEngine::default().prepare(PromptKind::Primary, &mut state),
            Err(9)
        ));
        assert_eq!(state.last_status, 7);
    }
}
