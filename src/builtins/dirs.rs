use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use std::env;
use std::io::Write;

// For now, we stub redirects internally as we change the signature to match BuiltinRunner
pub const COMMAND_INFO_PUSHD: CommandInfo = CommandInfo {
    name: "dir.pushd",
    description: "Add a directory to the directory stack, or rotate the stack.",
    usage: "dir.pushd [-n] [+N | -N | dir]\n\nAdds a directory to the top of the directory stack, or rotates the stack, making the new top of the stack the current working directory.",
    run: pushd_runner,
};

pub fn pushd_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    match pushd(args, state, None) {
        Ok(code) => (ExecutionResult::KeepRunning, code),
        Err(e) => {
            errln!("cerf: {}", e);
            (ExecutionResult::KeepRunning, 1)
        }
    }
}

pub const COMMAND_INFO_POPD: CommandInfo = CommandInfo {
    name: "dir.popd",
    description: "Remove directories from the directory stack.",
    usage: "dir.popd [-n] [+N | -N]\n\nRemoves entries from the directory stack.",
    run: popd_runner,
};

pub fn popd_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    match popd(args, state, None) {
        Ok(code) => (ExecutionResult::KeepRunning, code),
        Err(e) => {
            errln!("cerf: {}", e);
            (ExecutionResult::KeepRunning, 1)
        }
    }
}

pub const COMMAND_INFO_DIRS: CommandInfo = CommandInfo {
    name: "dir.dirs",
    description: "Display the list of currently remembered directories.",
    usage: "dir.dirs [-clpv] [+N] [-N]\n\nDisplay the list of currently remembered directories.",
    run: dirs_runner,
};

pub fn dirs_runner(_args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    let code = run_dirs("dir.dirs", state, None);
    (ExecutionResult::KeepRunning, code)
}

pub fn pushd(
    args: &[String],
    state: &mut ShellState,
    stdout_redirect: Option<std::fs::File>,
) -> Result<i32, String> {
    let current = env::current_dir().map_err(|e| e.to_string())?;

    if args.is_empty() {
        if state.dir_stack.is_empty() {
            return Err("pushd: no other directory".to_string());
        }

        let top = state.dir_stack.pop().unwrap();

        if env::set_current_dir(&top).is_err() {
            state.dir_stack.push(top.clone());
            return Err(format!(
                "pushd: no such file or directory: {}",
                top.display()
            ));
        }

        crate::builtins::cd::update_oldpwd(state, &current);
        state.dir_stack.push(current);

        crate::builtins::cd::update_pwd(state);
        let code = run_dirs("dir.pushd", state, stdout_redirect);
        return Ok(code);
    }

    let target = crate::engine::expand_home(&args[0]);

    if env::set_current_dir(&target).is_err() {
        return Err(format!(
            "pushd: no such file or directory: {}",
            target.display()
        ));
    }

    crate::builtins::cd::update_oldpwd(state, &current);
    state.dir_stack.push(current);

    crate::builtins::cd::update_pwd(state);
    let code = run_dirs("dir.pushd", state, stdout_redirect);
    Ok(code)
}

pub fn popd(
    _args: &[String],
    state: &mut ShellState,
    stdout_redirect: Option<std::fs::File>,
) -> Result<i32, String> {
    if state.dir_stack.is_empty() {
        return Err("popd: directory stack empty".to_string());
    }

    let current = env::current_dir().map_err(|e| e.to_string())?;
    let target = state.dir_stack.pop().unwrap();

    if env::set_current_dir(&target).is_err() {
        state.dir_stack.push(target.clone());
        return Err(format!(
            "popd: no such file or directory: {}",
            target.display()
        ));
    }

    crate::builtins::cd::update_oldpwd(state, &current);

    crate::builtins::cd::update_pwd(state);
    let code = run_dirs("dir.popd", state, stdout_redirect);
    Ok(code)
}

pub fn run_dirs(name: &str, state: &ShellState, stdout_redirect: Option<std::fs::File>) -> i32 {
    let Ok(current) = env::current_dir() else {
        return 0;
    };
    if let Some(mut f) = stdout_redirect {
        let _ = write!(f, "{}", current.display());
        for dir in state.dir_stack.iter().rev() {
            let _ = write!(f, " {}", dir.display());
        }
        let _ = writeln!(f);
        return 0;
    }
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let result: Result<(), std::io::Error> = (|| {
        write!(out, "{}", current.display())?;
        for dir in state.dir_stack.iter().rev() {
            write!(out, " {}", dir.display())?;
        }
        writeln!(out)?;
        out.flush()
    })();
    match result {
        Ok(()) => 0,
        Err(error) => crate::shellio::stdout_exit_for(name, &error),
    }
}
