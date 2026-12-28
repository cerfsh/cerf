use crate::builtins::registry::CommandInfo;
use crate::engine::path::find_executables;
use crate::engine::state::{ExecutionResult, ShellState};
use std::io::Write as _;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "sys.which",
    description: "Locate a command.",
    usage: "sys.which [-as] [--] COMMAND...\n\nPrint the full path of each executable COMMAND found in PATH.\nExits 0 if all commands are found, 1 if any is missing, and 2 on error.\n\nOptions:\n  -a, --all      Print all matching pathnames of each argument\n  -s, --silent   No output, only return exit status\n      --help     Display this help and exit\n      --version  Print version information and exit",
    run: runner,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Options {
    all: bool,
    silent: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Search {
        options: Options,
        commands: Vec<String>,
    },
    Help,
    Version,
}

fn parse_args(args: &[String]) -> Result<Action, String> {
    let mut options = Options::default();
    let mut commands = Vec::new();
    let mut parse_options = true;

    for argument in args {
        let arg = argument.as_str();
        if parse_options && arg == "--" {
            parse_options = false;
        } else if parse_options && arg.starts_with("--") {
            match arg {
                "--all" => options.all = true,
                "--silent" => options.silent = true,
                "--help" => return Ok(Action::Help),
                "--version" => return Ok(Action::Version),
                _ => return Err(format!("unknown option: {arg}")),
            }
        } else if parse_options && arg.starts_with('-') && arg != "-" {
            for option in arg[1..].chars() {
                match option {
                    'a' => options.all = true,
                    's' => options.silent = true,
                    _ => return Err(format!("unknown option: -{option}")),
                }
            }
        } else {
            parse_options = false;
            commands.push(argument.clone());
        }
    }

    if commands.is_empty() {
        return Err("missing operand".to_string());
    }

    Ok(Action::Search { options, commands })
}

fn write_lines(lines: &[&str]) -> (ExecutionResult, i32) {
    let mut stdout = std::io::stdout().lock();
    for line in lines {
        if let Err(error) = writeln!(stdout, "{line}") {
            drop(stdout);
            eprintln!("cerf: sys.which: write error: {error}");
            return (ExecutionResult::KeepRunning, 1);
        }
    }
    if let Err(error) = stdout.flush() {
        drop(stdout);
        eprintln!("cerf: sys.which: write error: {error}");
        return (ExecutionResult::KeepRunning, 1);
    }
    (ExecutionResult::KeepRunning, 0)
}

pub fn runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    let action = match parse_args(args) {
        Ok(action) => action,
        Err(message) => {
            eprintln!("cerf: sys.which: {message}");
            return (ExecutionResult::KeepRunning, 2);
        }
    };

    match action {
        Action::Help => write_lines(&[COMMAND_INFO.usage]),
        Action::Version => {
            let version = format!("sys.which (cerf) {}", env!("CARGO_PKG_VERSION"));
            write_lines(&[&version])
        }
        Action::Search { options, commands } => {
            let path_var = state.get_var_string("PATH");
            let pathext_var = state.get_var_string("PATHEXT");
            let mut all_found = true;
            let mut lines = Vec::new();

            for cmd in &commands {
                let matches = find_executables(
                    cmd,
                    path_var.as_deref(),
                    pathext_var.as_deref(),
                    options.all && !options.silent,
                );
                if matches.is_empty() {
                    all_found = false;
                    if options.silent {
                        break;
                    }
                } else if !options.silent {
                    for path in matches {
                        lines.push(path.display().to_string());
                    }
                }
            }

            if !options.silent && !lines.is_empty() {
                let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
                let (_, code) = write_lines(&refs);
                if code != 0 {
                    return (ExecutionResult::KeepRunning, code);
                }
            }

            (ExecutionResult::KeepRunning, if all_found { 0 } else { 1 })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use crate::engine::state::Variable;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| (*value).to_string()).collect()
    }

    #[test]
    fn parses_short_long_combined_options_and_double_dash() {
        assert_eq!(
            parse_args(&args(&["sh"])),
            Ok(Action::Search {
                options: Options::default(),
                commands: args(&["sh"]),
            })
        );
        assert_eq!(
            parse_args(&args(&["-as", "sh", "ls"])),
            Ok(Action::Search {
                options: Options {
                    all: true,
                    silent: true,
                },
                commands: args(&["sh", "ls"]),
            })
        );
        assert_eq!(
            parse_args(&args(&["--all", "--silent", "--", "-a", "--help"])),
            Ok(Action::Search {
                options: Options {
                    all: true,
                    silent: true,
                },
                commands: args(&["-a", "--help"]),
            })
        );
        assert_eq!(
            parse_args(&args(&["sh", "-a"])),
            Ok(Action::Search {
                options: Options::default(),
                commands: args(&["sh", "-a"]),
            })
        );
        assert_eq!(
            parse_args(&args(&["-"])),
            Ok(Action::Search {
                options: Options::default(),
                commands: args(&["-"]),
            })
        );
    }

    #[test]
    fn recognizes_help_version_and_rejects_invalid_invocations() {
        assert_eq!(parse_args(&args(&["--help"])), Ok(Action::Help));
        assert_eq!(parse_args(&args(&["--version"])), Ok(Action::Version));
        assert_eq!(parse_args(&args(&["-a", "--help"])), Ok(Action::Help));

        assert!(parse_args(&args(&[])).is_err());
        assert!(parse_args(&args(&["-a"])).is_err());
        assert!(parse_args(&args(&["-s"])).is_err());
        assert!(parse_args(&args(&["--"])).is_err());
        assert!(parse_args(&args(&["-z", "sh"])).is_err());
        assert!(parse_args(&args(&["-az", "sh"])).is_err());
        assert!(parse_args(&args(&["--bogus", "sh"])).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn finds_first_or_all_executables_in_state_path_and_skips_non_executables() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("tempdir");
        let nonexec_dir = dir.path().join("nonexec");
        let first_dir = dir.path().join("first");
        let second_dir = dir.path().join("second");
        std::fs::create_dir_all(&nonexec_dir).expect("mkdir");
        std::fs::create_dir_all(&first_dir).expect("mkdir");
        std::fs::create_dir_all(&second_dir).expect("mkdir");

        // Directory with the same name as command must not match.
        std::fs::create_dir(nonexec_dir.join("tool")).expect("mkdir tool");
        // Regular non-executable file must not match.
        let bad_file = nonexec_dir.join("other");
        std::fs::write(&bad_file, b"plain").expect("write");

        let first_tool = first_dir.join("tool");
        std::fs::write(&first_tool, b"#!/bin/sh\n").expect("write");
        std::fs::set_permissions(&first_tool, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");

        let second_tool = second_dir.join("tool");
        std::fs::write(&second_tool, b"#!/bin/sh\n").expect("write");
        std::fs::set_permissions(&second_tool, std::fs::Permissions::from_mode(0o755))
            .expect("chmod");

        let mut state = ShellState::new();
        let path_val = format!(
            "{}:{}:{}",
            nonexec_dir.display(),
            first_dir.display(),
            second_dir.display()
        );
        state.set_var("PATH", Variable::new_string(path_val));

        let path_str = state.get_var_string("PATH");
        assert_eq!(
            find_executables("tool", path_str.as_deref(), None, false),
            vec![first_tool.clone()]
        );
        assert_eq!(
            find_executables("tool", path_str.as_deref(), None, true),
            vec![first_tool, second_tool]
        );
        assert!(find_executables("other", path_str.as_deref(), None, false).is_empty());
        assert!(find_executables("", path_str.as_deref(), None, false).is_empty());
        assert!(find_executables("tool", Some(""), None, false).is_empty());
        assert!(find_executables("tool", None, None, false).is_empty());

        let (_, code) = runner(&args(&["-s", "tool"]), &mut state);
        assert_eq!(code, 0);
        let (_, code) = runner(&args(&["-s", "tool", "missing"]), &mut state);
        assert_eq!(code, 1);
    }
}
