use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use std::env;
use std::io::Write;

pub const COMMAND_INFO_CD: CommandInfo = CommandInfo {
    name: "dir.cd",
    description: "Change the shell working directory.",
    usage: "dir.cd <dir>\n\nChange the current directory to DIR.",
    run: cd_runner,
};

pub const COMMAND_INFO_PWD: CommandInfo = CommandInfo {
    name: "dir.pwd",
    description: "Print the name of the current working directory.",
    usage: "dir.pwd\n\nPrint the absolute pathname of the current working directory.",
    run: pwd_runner,
};

pub fn pwd_runner(_args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    let code = pwd();
    (ExecutionResult::KeepRunning, code)
}

pub fn cd_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    match run(args, state) {
        Ok(()) => (ExecutionResult::KeepRunning, 0),
        Err(e) => {
            errln!("cerf: cd: {}", e);
            (ExecutionResult::KeepRunning, 1)
        }
    }
}

pub fn run(args: &[String], state: &mut ShellState) -> Result<(), String> {
    let current = env::current_dir().map_err(|e| e.to_string())?;

    let target = if args.is_empty() {
        return Err("too few arguments".to_string());
    } else if args[0] == "-" {
        // POSIX: cd - is equivalent to cd "$OLDPWD"
        // Use $OLDPWD first, fall back to internal previous_dir only if unset/empty.
        // However, if previous_dir contains non-UTF-8 bytes, prefer the exact PathBuf
        // over the lossy $OLDPWD string to avoid corruption.
        match &state.previous_dir {
            Some(prev) if prev.to_str().is_none() => prev.clone(),
            _ => state
                .get_var_string("OLDPWD")
                .filter(|s| !s.is_empty())
                .map(std::path::PathBuf::from)
                .or_else(|| state.previous_dir.clone())
                .ok_or("OLDPWD not set".to_string())?,
        }
    } else {
        crate::engine::expand_home(&args[0])
    };

    if env::set_current_dir(&target).is_err() {
        // Standard error message
        return Err(format!("no such file or directory: {}", target.display()));
    }

    // Update internal previous_dir and OLDPWD variable
    update_oldpwd(state, &current);

    update_pwd(state);
    Ok(())
}

/// Update `OLDPWD` in the shell's variables and in the process environment
/// to reflect the directory we are leaving. Respects readonly attribute.
pub fn update_oldpwd(state: &mut ShellState, old_cwd: &std::path::Path) {
    state.previous_dir = Some(old_cwd.to_path_buf());
    let old_pwd = old_cwd.to_string_lossy().to_string();

    if let Some(var) = state.get_var_mut("OLDPWD") {
        if var.readonly {
            // Silently skip update if readonly (internal state is still updated)
            return;
        }
        var.value = crate::engine::state::VarValue::String(old_pwd.clone());
        if !var.exported {
            // Variable exists but is not exported; don't update env
            return;
        }
    } else {
        let mut var = crate::engine::state::Variable::new_string(old_pwd.clone());
        var.exported = true;
        state.set_var("OLDPWD", var);
    }

    unsafe {
        env::set_var("OLDPWD", old_pwd);
    }
}

/// Refresh `PWD` in the shell's variables and in the process environment
/// after a successful directory change.
pub fn update_pwd(state: &mut ShellState) {
    if let Ok(new_cwd) = env::current_dir() {
        let new_pwd = new_cwd.to_string_lossy().to_string();
        let mut var = crate::engine::state::Variable::new_string(new_pwd.clone());
        var.exported = true;
        state.set_var("PWD", var);
        unsafe {
            env::set_var("PWD", new_pwd);
        }
    }
}

pub fn pwd() -> i32 {
    match env::current_dir() {
        Ok(path) => {
            let stdout = std::io::stdout();
            let mut out = stdout.lock();
            match writeln!(out, "{}", path.display()).and_then(|()| out.flush()) {
                Ok(()) => 0,
                Err(error) => crate::shellio::stdout_exit_for("dir.pwd", &error),
            }
        }
        Err(e) => {
            errln!("pwd: {}", e);
            0
        }
    }
}
