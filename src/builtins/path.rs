use crate::builtins::registry::CommandInfo;
use crate::engine::path as path_util;
use crate::engine::state::{ExecutionResult, ShellState};
use std::io::{self, Write};
use std::path::PathBuf;

pub const COMMAND_INFO_JOIN: CommandInfo = CommandInfo {
    name: "path.join",
    description: "Join relative path parts beneath a base path.",
    usage: "path.join BASE PART...\n\nJoin relative path parts beneath BASE. Parts that escape BASE or begin\nwith a root or platform prefix are rejected. This is lexical and does\nnot resolve symlinks.",
    run: run_join,
};

pub const COMMAND_INFO_BASE: CommandInfo = CommandInfo {
    name: "path.base",
    description: "Print the final file name in a path.",
    usage: "path.base PATH\n\nPrint the final file name, including its extension.",
    run: run_base,
};

pub const COMMAND_INFO_DIR: CommandInfo = CommandInfo {
    name: "path.dir",
    description: "Print the parent directory of a path.",
    usage: "path.dir PATH\n\nPrint the parent directory. Print . when PATH has no parent.",
    run: run_dir,
};

pub const COMMAND_INFO_EXT: CommandInfo = CommandInfo {
    name: "path.ext",
    description: "Print the file extension in a path.",
    usage: "path.ext PATH\n\nPrint the extension without a leading dot, or an empty line when\nPATH has no extension.",
    run: run_ext,
};

pub const COMMAND_INFO_ABS: CommandInfo = CommandInfo {
    name: "path.abs",
    description: "Resolve and normalize an absolute path lexically.",
    usage: "path.abs PATH\n\nResolve PATH against the current directory when relative, then normalize\nit lexically. PATH does not need to exist; symlinks are not resolved.",
    run: run_abs,
};

pub const COMMAND_INFO_REL: CommandInfo = CommandInfo {
    name: "path.rel",
    description: "Compute a relative path between two paths.",
    usage: "path.rel TARGET [FROM]\n\nPrint the relative path from FROM to TARGET. FROM defaults to the\ncurrent directory. Both paths are normalized lexically.",
    run: run_rel,
};

#[derive(Debug)]
struct PathError {
    code: i32,
    message: String,
}

impl PathError {
    fn usage(message: impl Into<String>) -> Self {
        Self {
            code: 2,
            message: message.into(),
        }
    }

    fn runtime(message: impl Into<String>) -> Self {
        Self {
            code: 1,
            message: message.into(),
        }
    }
}

type Outcome = Result<String, PathError>;

pub fn run_join(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO_JOIN.name, join(args))
}

pub fn run_base(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO_BASE.name, base(args))
}

pub fn run_dir(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO_DIR.name, dir(args))
}

pub fn run_ext(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO_EXT.name, ext(args))
}

pub fn run_abs(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO_ABS.name, absolute(args))
}

pub fn run_rel(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    report(COMMAND_INFO_REL.name, relative(args))
}

fn report(command: &str, outcome: Outcome) -> (ExecutionResult, i32) {
    match outcome {
        Ok(value) => match write_line(&value) {
            Ok(()) => (ExecutionResult::KeepRunning, 0),
            Err(error) => report_error(command, PathError::runtime(error.to_string())),
        },
        Err(error) => report_error(command, error),
    }
}

fn report_error(command: &str, error: PathError) -> (ExecutionResult, i32) {
    eprintln!("cerf: {}: {}", command, error.message);
    (ExecutionResult::KeepRunning, error.code)
}

fn write_line(value: &str) -> io::Result<()> {
    let stdout = io::stdout();
    let mut output = stdout.lock();
    writeln!(output, "{value}")?;
    output.flush()
}

fn one_path(args: &[String], command: &str) -> Result<PathBuf, PathError> {
    if args.len() != 1 {
        return Err(PathError::usage(format!(
            "expected exactly one PATH (see `{command}` help)"
        )));
    }
    Ok(path_util::expand_home(&args[0]))
}

fn current_dir() -> Result<PathBuf, PathError> {
    std::env::current_dir()
        .map_err(|error| PathError::runtime(format!("could not get current directory: {error}")))
}

fn join(args: &[String]) -> Outcome {
    if args.len() < 2 {
        return Err(PathError::usage("expected BASE and at least one PART"));
    }
    let cwd = current_dir()?;
    let base = path_util::expand_home(&args[0]);
    let parts: Vec<_> = args[1..]
        .iter()
        .map(|part| path_util::expand_home(part))
        .collect();
    path_util::safe_join(&base, &parts, &cwd)
        .map(|path| path.display().to_string())
        .map_err(PathError::runtime)
}

fn base(args: &[String]) -> Outcome {
    let path = one_path(args, COMMAND_INFO_BASE.name)?;
    let name = path
        .file_name()
        .ok_or_else(|| PathError::runtime("path has no file name"))?;
    Ok(name.to_string_lossy().into_owned())
}

fn dir(args: &[String]) -> Outcome {
    let path = one_path(args, COMMAND_INFO_DIR.name)?;
    let parent = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        Some(_) => PathBuf::from("."),
        None if path.has_root() => path,
        None => PathBuf::from("."),
    };
    Ok(parent.display().to_string())
}

fn ext(args: &[String]) -> Outcome {
    let path = one_path(args, COMMAND_INFO_EXT.name)?;
    Ok(path
        .extension()
        .map(|extension| extension.to_string_lossy().into_owned())
        .unwrap_or_default())
}

fn absolute(args: &[String]) -> Outcome {
    let path = one_path(args, COMMAND_INFO_ABS.name)?;
    let cwd = current_dir()?;
    path_util::absolute(&path, &cwd)
        .map(|path| path.display().to_string())
        .map_err(PathError::runtime)
}

fn relative(args: &[String]) -> Outcome {
    if !(1..=2).contains(&args.len()) {
        return Err(PathError::usage("expected TARGET and optional FROM"));
    }
    let cwd = current_dir()?;
    let target = path_util::expand_home(&args[0]);
    let from = args
        .get(1)
        .map(|path| path_util::expand_home(path))
        .unwrap_or_else(|| cwd.clone());
    path_util::relative(&target, &from, &cwd)
        .map(|path| path.display().to_string())
        .map_err(PathError::runtime)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn path_components_match_standard_path_semantics() {
        assert_eq!(base(&args(&["archive.tar.gz"])).unwrap(), "archive.tar.gz");
        assert_eq!(dir(&args(&["alpha/beta"])).unwrap(), "alpha");
        assert_eq!(dir(&args(&["single"])).unwrap(), ".");
        assert_eq!(ext(&args(&["archive.tar.gz"])).unwrap(), "gz");
        assert_eq!(ext(&args(&[".profile"])).unwrap(), "");
        assert_eq!(ext(&args(&["README"])).unwrap(), "");
    }

    #[test]
    fn join_requires_a_base_and_part() {
        assert_eq!(join(&args(&[])).unwrap_err().code, 2);
        assert_eq!(join(&args(&["base"])).unwrap_err().code, 2);
    }

    #[test]
    fn single_path_commands_reject_extra_arguments() {
        assert_eq!(base(&args(&["a", "b"])).unwrap_err().code, 2);
        assert_eq!(dir(&args(&[])).unwrap_err().code, 2);
        assert_eq!(ext(&args(&["a", "b"])).unwrap_err().code, 2);
        assert_eq!(absolute(&args(&[])).unwrap_err().code, 2);
    }

    #[test]
    fn relative_accepts_an_optional_origin() {
        assert_eq!(relative(&args(&[])).unwrap_err().code, 2);
        assert_eq!(relative(&args(&["a", "b", "c"])).unwrap_err().code, 2);
    }

    #[test]
    fn path_commands_are_registered_as_independent_builtins() {
        for command in [
            &COMMAND_INFO_JOIN,
            &COMMAND_INFO_BASE,
            &COMMAND_INFO_DIR,
            &COMMAND_INFO_EXT,
            &COMMAND_INFO_ABS,
            &COMMAND_INFO_REL,
        ] {
            assert!(crate::builtins::registry::find_command(command.name).is_some());
        }
    }
}
