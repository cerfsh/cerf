use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO_TETHER: CommandInfo = CommandInfo {
    name: "job.tether",
    description: "Tether a job to the shell.",
    usage: "job.tether [pid]\n\nTether a job so it terminates when the shell exits (Windows only).",
    run: tether_runner,
};

pub fn tether_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    let code = run_tether(args, state);
    (ExecutionResult::KeepRunning, code)
}

pub const COMMAND_INFO_UNTETHER: CommandInfo = CommandInfo {
    name: "job.untether",
    description: "Untether a job from the shell.",
    usage: "job.untether [pid]\n\nUntether a job so it survives when the shell exits (Windows only).",
    run: untether_runner,
};

pub fn untether_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    let code = run_untether(args, state);
    (ExecutionResult::KeepRunning, code)
}

pub fn run_tether(args: &[String], state: &mut ShellState) -> i32 {
    set_tether(args, state, true)
}

pub fn run_untether(args: &[String], state: &mut ShellState) -> i32 {
    set_tether(args, state, false)
}

fn set_tether(args: &[String], state: &mut ShellState, tether: bool) -> i32 {
    let mut code = 0;

    if args.is_empty() {
        if tether {
            errln!("cerf: tether: usage: tether jobspec ...");
        } else {
            errln!("cerf: untether: usage: untether jobspec ...");
        }
        return 1;
    }

    for arg in args {
        match crate::engine::job_control::resolve_job_specifier(arg, state) {
            Ok(id) => {
                #[cfg(windows)]
                if let Some(job) = state.jobs.get(&id) {
                    unsafe {
                        let mut limit_info: windows_sys::Win32::System::JobObjects::JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                        if tether {
                            limit_info.BasicLimitInformation.LimitFlags = windows_sys::Win32::System::JobObjects::JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                        }
                        let success = windows_sys::Win32::System::JobObjects::SetInformationJobObject(
                            job.job_handle as _,
                            windows_sys::Win32::System::JobObjects::JobObjectExtendedLimitInformation,
                            &limit_info as *const _ as *const std::ffi::c_void,
                            std::mem::size_of_val(&limit_info) as u32,
                        );
                        if success == 0 {
                            errln!("cerf: failed to set tether on job {}", id);
                            code = 1;
                        } else {
                            use std::io::Write;
                            let stdout = std::io::stdout();
                            let mut out = stdout.lock();
                            let label = if tether { "tethered" } else { "untethered" };
                            if let Err(error) = writeln!(out, "[{}] {}", id, label)
                                && error.kind() != std::io::ErrorKind::BrokenPipe
                            {
                                code = crate::shellio::stdout_exit_for(
                                    if tether { "job.tether" } else { "job.untether" },
                                    &error,
                                );
                            }
                        }
                    }
                }
                #[cfg(unix)]
                if state.jobs.contains_key(&id) {
                    errln!("cerf: tether/untether is not supported on Unix.");
                    code = 1;
                }
            }
            Err(e) => {
                errln!("cerf: {}", e);
                code = 1;
            }
        }
    }

    code
}
