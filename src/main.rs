#[macro_use]
mod shellio;

mod builtins;
mod engine;
mod parser;
mod prompt;
mod signals;

use engine::ShellState;
use rustyline::error::ReadlineError;
use rustyline::{Editor, history::DefaultHistory};
use std::env;
use std::io::Write;
use std::process::ExitCode;
use std::sync::atomic::AtomicUsize;

/// Foreground job tracked for the Windows console control handler. On Windows
/// this is the process-group leader PID targeted by Ctrl-C forwarding; it is
/// unused on Unix, where the foreground job owns the terminal directly.
pub static FG_JOB: AtomicUsize = AtomicUsize::new(0);

/// Parsed command-line invocation.
enum Cli {
    InternalBuiltin {
        private_pipe: bool,
        name: String,
        args: Vec<String>,
    },
    Script {
        script: String,
        positional: Vec<String>,
    },
    Version,
    Interactive,
}

fn parse_cli(args: &[String]) -> Result<Cli, String> {
    let Some(first) = args.get(1) else {
        return Ok(Cli::Interactive);
    };

    match first.as_str() {
        "--internal-builtin" | "--internal-pipe-builtin" => {
            let Some(name) = args.get(2) else {
                return Err(format!("{first} requires a builtin name"));
            };
            Ok(Cli::InternalBuiltin {
                private_pipe: first == "--internal-pipe-builtin",
                name: name.clone(),
                args: args[3..].to_vec(),
            })
        }
        "-c" => {
            let Some(script) = args.get(2) else {
                return Err("-c requires a script".to_string());
            };
            // Everything after the script becomes the positional parameters
            // ($1, $2, ...) for this invocation.
            Ok(Cli::Script {
                script: script.clone(),
                positional: args[3..].to_vec(),
            })
        }
        "--version" => {
            if args.len() != 2 {
                return Err("--version takes no arguments".to_string());
            }
            Ok(Cli::Version)
        }
        option if option.starts_with('-') => Err(format!("unknown option: {}", option)),
        operand => Err(format!("unexpected argument: {}", operand)),
    }
}

fn main() -> ExitCode {
    // Non-Unicode arguments are converted lossily instead of panicking, so
    // the shell still starts when a caller passes arbitrary bytes.
    let args: Vec<String> = env::args_os()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();

    let cli = match parse_cli(&args) {
        Ok(cli) => cli,
        Err(error) => {
            errln!("cerf: {}", error);
            errln!("Usage: cerf [-c SCRIPT [args...]] [--version]");
            return ExitCode::from(2);
        }
    };

    match cli {
        Cli::InternalBuiltin {
            private_pipe,
            name,
            args,
        } => {
            let run = || run_internal_builtin(&name, &args);
            let status = if private_pipe {
                builtins::stdin::with_private_pipe(run)
            } else {
                run()
            };
            return ExitCode::from(status as u8);
        }
        Cli::Version => {
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            match writeln!(out, "v{}", env!("CARGO_PKG_VERSION")) {
                Ok(()) => return ExitCode::SUCCESS,
                Err(error) => {
                    if error.kind() == std::io::ErrorKind::BrokenPipe {
                        return ExitCode::SUCCESS;
                    }
                    errln!("cerf: write error: {}", error);
                    return ExitCode::from(1);
                }
            }
        }
        Cli::Script { script, positional } => {
            // Without this, SIGTTOU keeps its default action and the child's
            // `tcsetpgrp` stops it, hanging `-c` on a controlling terminal.
            signals::init();
            let mut state = ShellState::new();
            let inherited = apply_internal_snapshot(&mut state);
            // Internal script children have no CLI operands and keep the
            // positional parameters carried by the snapshot.
            if !inherited || !positional.is_empty() {
                state.set_positional_parameters(&positional);
            }
            #[cfg(windows)]
            start_iocp_receiver(&mut state);
            let code = match parser::parse_pipeline(&script, &state.variables) {
                Some(entries) => engine::execute_list(entries, &mut state).1,
                None if parser::is_blank_or_comment_only(&script) => 0,
                None => 2,
            };
            return ExitCode::from(code as u8);
        }
        Cli::Interactive => {}
    }

    signals::init();

    // Initialize job control
    #[cfg(unix)]
    {
        let pid = nix::unistd::getpid();
        let _ = nix::unistd::setpgid(pid, pid);
        let _ = nix::unistd::tcsetpgrp(
            unsafe { std::os::fd::BorrowedFd::borrow_raw(nix::libc::STDIN_FILENO) },
            pid,
        );
    }

    let mut state = ShellState::new();

    #[cfg(unix)]
    {
        state.shell_pgid = Some(nix::unistd::Pid::from_raw(nix::unistd::getpid().as_raw()));
    }

    // Source the user profile (~/.cerfrc) for interactive sessions.
    source_profile(&mut state);

    let config = rustyline::Config::builder().bracketed_paste(true).build();
    let mut rl = match Editor::<(), DefaultHistory>::with_config(config) {
        Ok(editor) => editor,
        Err(error) => {
            errln!("cerf: {}", error);
            return ExitCode::FAILURE;
        }
    };
    // Rustyline's Unix renderer uses styled prompts when a highlighter exists.
    // The unit helper supplies an identity highlighter; layout uses raw text.
    rl.set_helper(Some(()));

    #[cfg(windows)]
    start_iocp_receiver(&mut state);

    let mut input_buffer = String::new();
    let mut prompts = prompt::PromptEngine::default();
    let mut shell_status = 0u8;
    loop {
        // Poll for any background jobs that have finished.
        engine::job_control::update_jobs(&mut state);

        // Ensure shell owns the terminal
        #[cfg(unix)]
        engine::job_control::restore_terminal(&state);

        let kind = if input_buffer.is_empty() {
            prompt::PromptKind::Primary
        } else {
            prompt::PromptKind::Continuation
        };
        let prompt = match prompts.prepare(kind, &mut state) {
            Ok(prompt) => prompt,
            Err(code) => {
                shell_status = code as u8;
                break;
            }
        };

        let readline = rl.readline(&prompt);
        match readline {
            Ok(line) => {
                let trimmed = line.trim_end();

                // Explicit comma continuation (kept for backwards compat).
                if let Some(stripped) = trimmed.strip_suffix(',') {
                    input_buffer.push_str(stripped);
                    continue;
                }

                if input_buffer.is_empty() {
                    input_buffer.push_str(&line);
                } else {
                    // Separate accumulated lines with a real newline so
                    // the parser sees them as distinct commands.
                    input_buffer.push('\n');
                    input_buffer.push_str(&line);
                }

                // If the input looks incomplete (unbalanced braces, trailing
                // operator, etc.), keep reading the next line.
                if parser::is_incomplete(&input_buffer) {
                    continue;
                }

                let input = input_buffer.trim().to_string();
                input_buffer.clear();

                if input.is_empty() {
                    continue;
                }
                let _ = rl.add_history_entry(&input);
                state.add_history(&input);

                let (result, code) = execute_interactive(&input, &mut prompts, &mut state);
                if let engine::ExecutionResult::Exit = result {
                    shell_status = code as u8;
                    break;
                }
            }
            Err(ReadlineError::Interrupted) => {
                input_buffer.clear();
                state.last_status = 130;
                continue;
            }
            Err(ReadlineError::Eof) => {
                if !input_buffer.is_empty() {
                    let input = input_buffer.trim().to_string();
                    input_buffer.clear();
                    let (_, code) = execute_interactive(&input, &mut prompts, &mut state);
                    shell_status = code as u8;
                }
                noteln!("exit");
                break;
            }
            Err(err) => {
                errln!("Error: {:?}", err);
                break;
            }
        }
    }
    ExitCode::from(shell_status)
}

/// One accepted REPL input is one lifecycle event, even when it contains
/// functions, loops, pipelines, or multiple command-list entries.
fn execute_interactive(
    input: &str,
    prompts: &mut prompt::PromptEngine,
    state: &mut ShellState,
) -> (engine::ExecutionResult, i32) {
    use builtins::eval::{ParsedSource, parse_source};
    use engine::ExecutionResult;

    let entries = match parse_source(input, state) {
        ParsedSource::Commands(entries) => entries,
        ParsedSource::Empty => return (ExecutionResult::KeepRunning, state.last_status),
        ParsedSource::Invalid => {
            state.last_status = 2;
            return (ExecutionResult::KeepRunning, 2);
        }
    };
    let started = match prompts.begin_command(input, state) {
        Ok(started) => started,
        Err(code) => return (ExecutionResult::Exit, code),
    };
    let (result, code) = engine::execute_list(entries, state);
    if let Err(exit_code) = prompts.finish_command(started, code, state) {
        return (ExecutionResult::Exit, exit_code);
    }
    (result, code)
}

fn run_internal_builtin(name: &str, args: &[String]) -> i32 {
    let Some(command) = builtins::registry::find_command(name) else {
        errln!("cerf: {}: not a shell builtin", name);
        return 127;
    };
    let mut state = ShellState::new();
    state.internal_builtin = true;
    apply_internal_snapshot(&mut state);
    #[cfg(windows)]
    start_iocp_receiver(&mut state);
    (command.run)(args, &mut state).1
}

/// Start the Windows completion-port reader that delivers job-object events
/// to [`ShellState::iocp_receiver`].
///
/// `wait` and `fg` block until those messages mark the job done, so every
/// launch mode that can start background jobs needs this thread — not just
/// the interactive REPL.
#[cfg(windows)]
fn start_iocp_receiver(state: &mut ShellState) {
    let (tx, rx) = std::sync::mpsc::channel::<engine::job_control::IocpMessage>();
    state.iocp_receiver = Some(rx);
    let handle = state.iocp_handle;

    std::thread::spawn(move || {
        use windows_sys::Win32::System::IO::GetQueuedCompletionStatus;

        loop {
            let mut num_bytes = 0;
            let mut comp_key = 0;
            let mut overlapped = std::ptr::null_mut();

            let res = unsafe {
                GetQueuedCompletionStatus(
                    handle as _,
                    &mut num_bytes,
                    &mut comp_key,
                    &mut overlapped,
                    windows_sys::Win32::System::Threading::INFINITE,
                )
            };

            if res != 0 {
                let msg = num_bytes;
                let event_job_id = comp_key;
                let pid = overlapped as usize as u32;

                let _ = tx.send(engine::job_control::IocpMessage {
                    msg,
                    job_id: event_job_id,
                    pid,
                });
            }
        }
    });
}

/// Apply the launch-time state snapshot named by `CERF_INTERNAL_STATE`.
///
/// Returns true when a snapshot was applied. The file is removed only after
/// its magic and version validate, so an unrelated or stale environment value
/// can never delete an arbitrary file.
fn apply_internal_snapshot(state: &mut ShellState) -> bool {
    let Some(path) = env::var_os(engine::state::SNAPSHOT_ENV) else {
        return false;
    };
    // SAFETY: called before this process starts any threads.
    unsafe { env::remove_var(engine::state::SNAPSHOT_ENV) };
    let mut applied = false;
    match std::fs::read(&path) {
        Ok(bytes) => {
            if let Some(assignments) = state.apply_snapshot(&bytes) {
                applied = true;
                // Preserve the snapshot values of unexported variables when
                // merging the inherited environment.
                for (key, value) in env::vars_os() {
                    let key = key.to_string_lossy().into_owned();
                    let value = value.to_string_lossy().into_owned();
                    // PWD describes the directory in which this child was
                    // launched. Keep the snapshot's value when the parent
                    // was started with a stale inherited PWD.
                    if key == "PWD" {
                        continue;
                    }
                    match state.variables.get_mut(&key) {
                        Some(var) if var.exported => {
                            var.value = engine::state::VarValue::String(value);
                        }
                        Some(_) => {}
                        None => {
                            let mut var = engine::state::Variable::new_string(value);
                            var.exported = true;
                            state.variables.insert(key, var);
                        }
                    }
                }
                for (key, value) in assignments {
                    let var = state
                        .variables
                        .entry(key)
                        .or_insert_with(|| engine::state::Variable::new_string(String::new()));
                    var.value = engine::state::VarValue::String(value);
                    var.exported = true;
                }
            } else {
                errln!(
                    "cerf: warning: ignoring state snapshot not created by cerf: {}",
                    path.display()
                );
            }
        }
        Err(error) => errln!("cerf: warning: could not read state snapshot: {}", error),
    }
    if applied {
        let _ = std::fs::remove_file(&path);
    }
    applied
}

/// Source `~/.cerfrc` if it exists.
fn source_profile(state: &mut ShellState) {
    let home = state
        .get_var_string("HOME")
        .filter(|home| !home.is_empty())
        .map(std::path::PathBuf::from)
        .or_else(dirs::home_dir);
    if let Some(home) = home {
        let rc_path = home.join(".cerfrc");
        if rc_path.exists() {
            let path_str = rc_path.to_string_lossy().to_string();
            builtins::source::run(&[path_str], state);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(args: &[&str]) -> Result<Cli, String> {
        let mut argv = vec!["cerf".to_string()];
        argv.extend(args.iter().map(|arg| arg.to_string()));
        parse_cli(&argv)
    }

    #[test]
    fn parses_script_invocations_and_positional_arguments() {
        match parse(&["-c", "io.echo $1", "one", "two"]).expect("parse") {
            Cli::Script { script, positional } => {
                assert_eq!(script, "io.echo $1");
                assert_eq!(positional, vec!["one".to_string(), "two".to_string()]);
            }
            _ => panic!("expected script invocation"),
        }
    }

    #[test]
    fn rejects_malformed_invocations() {
        assert!(parse(&["-c"]).is_err());
        assert!(parse(&["--version", "extra"]).is_err());
        assert!(parse(&["--bogus"]).is_err());
        assert!(parse(&["script.cerf"]).is_err());
        assert!(parse(&["--internal-builtin"]).is_err());
        assert!(matches!(parse(&["--version"]), Ok(Cli::Version)));
        assert!(matches!(parse(&[]), Ok(Cli::Interactive)));
    }
}
