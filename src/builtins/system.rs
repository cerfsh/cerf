use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use std::path::PathBuf;

pub const COMMAND_INFO_EXIT: CommandInfo = CommandInfo {
    name: "sys.exit",
    description: "Exit the shell.",
    usage: "sys.exit [n]\n\nExit the shell with status N, or with the status of the last command.",
    run: exit_runner,
};

pub fn exit_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    let code = match args.first() {
        None => state.last_status,
        Some(arg) => match arg.parse::<i64>() {
            Ok(code) => (code & 0xff) as i32,
            Err(_) => {
                errln!("cerf: exit: {}: numeric argument required", arg);
                2
            }
        },
    };
    (ExecutionResult::Exit, code)
}

pub const COMMAND_INFO_CLEAR: CommandInfo = CommandInfo {
    name: "sys.clear",
    description: "Clear the terminal screen.",
    usage: "sys.clear\n\nClear the terminal screen.",
    run: clear_runner,
};

pub fn clear_runner(_args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    let code = clear();
    (ExecutionResult::KeepRunning, code)
}

pub const COMMAND_INFO_EXEC: CommandInfo = CommandInfo {
    name: "sys.exec",
    description: "Replace the shell with the given command.",
    usage: "sys.exec [command [arguments ...]]\n\nReplace the shell with the given command.",
    run: exec_runner,
};

pub const COMMAND_INFO_INFO: CommandInfo = CommandInfo {
    name: "sys.info",
    description: "Print system information.",
    usage: "sys.info [-asnrvmpio]\n\nPrint system information using the same fields and flags as uname.\nWith no option, print the kernel name.\n\nOptions:\n  -a, --all                Print all information, in the following order,\n                             omitting -p and -i when unknown\n  -s, --kernel-name        Print the kernel name\n  -n, --nodename           Print the network node hostname\n  -r, --kernel-release     Print the kernel release\n  -v, --kernel-version     Print the kernel version\n  -m, --machine            Print the machine hardware name\n  -p, --processor          Print the processor type\n  -i, --hardware-platform  Print the hardware platform\n  -o, --operating-system   Print the operating system\n      --help               Display this help and exit\n      --version            Print version information and exit",
    run: info_runner,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Selection {
    sysname: bool,
    nodename: bool,
    release: bool,
    version: bool,
    machine: bool,
    processor: bool,
    hardware_platform: bool,
    operating_system: bool,
}

impl Selection {
    fn all() -> Self {
        Self {
            sysname: true,
            nodename: true,
            release: true,
            version: true,
            machine: true,
            processor: true,
            hardware_platform: true,
            operating_system: true,
        }
    }

    fn is_empty(&self) -> bool {
        !(self.sysname
            || self.nodename
            || self.release
            || self.version
            || self.machine
            || self.processor
            || self.hardware_platform
            || self.operating_system)
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Info(Selection),
    Help,
    Version,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SystemInfo {
    kernel_name: String,
    nodename: String,
    kernel_release: String,
    kernel_version: String,
    machine: String,
    processor: Option<String>,
    hardware_platform: Option<String>,
    operating_system: String,
}

impl SystemInfo {
    fn render(&self, selection: Selection) -> String {
        let mut fields = Vec::new();
        if selection.sysname {
            fields.push(self.kernel_name.as_str());
        }
        if selection.nodename {
            fields.push(self.nodename.as_str());
        }
        if selection.release {
            fields.push(self.kernel_release.as_str());
        }
        if selection.version {
            fields.push(self.kernel_version.as_str());
        }
        if selection.machine {
            fields.push(self.machine.as_str());
        }
        if selection.processor
            && let Some(processor) = self.processor.as_deref()
        {
            fields.push(processor);
        }
        if selection.hardware_platform
            && let Some(platform) = self.hardware_platform.as_deref()
        {
            fields.push(platform);
        }
        if selection.operating_system {
            fields.push(self.operating_system.as_str());
        }
        fields.join(" ")
    }
}

fn parse_args(args: &[String]) -> Result<Action, String> {
    let mut selection = Selection::default();
    let mut parse_options = true;

    for argument in args {
        let argument = argument.as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && argument.starts_with("--") {
            match argument {
                "--all" => selection = Selection::all(),
                "--kernel-name" => selection.sysname = true,
                "--nodename" => selection.nodename = true,
                "--kernel-release" => selection.release = true,
                "--kernel-version" => selection.version = true,
                "--machine" => selection.machine = true,
                "--processor" => selection.processor = true,
                "--hardware-platform" => selection.hardware_platform = true,
                "--operating-system" => selection.operating_system = true,
                "--help" => return Ok(Action::Help),
                "--version" => return Ok(Action::Version),
                _ => return Err(format!("unknown option: {}", argument)),
            }
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            for option in argument[1..].chars() {
                match option {
                    'a' => selection = Selection::all(),
                    's' => selection.sysname = true,
                    'n' => selection.nodename = true,
                    'r' => selection.release = true,
                    'v' => selection.version = true,
                    'm' => selection.machine = true,
                    'p' => selection.processor = true,
                    'i' => selection.hardware_platform = true,
                    'o' => selection.operating_system = true,
                    _ => return Err(format!("unknown option: -{}", option)),
                }
            }
        } else {
            return Err(format!("extra operand: {}", argument));
        }
    }

    if selection.is_empty() {
        selection.sysname = true;
    }
    Ok(Action::Info(selection))
}

fn known_field(value: &str) -> Option<String> {
    let value = value.trim();
    if value.is_empty() || value.eq_ignore_ascii_case("unknown") {
        None
    } else {
        Some(value.to_string())
    }
}

#[cfg(unix)]
fn operating_system_name(kernel_name: &str) -> String {
    #[cfg(target_os = "linux")]
    {
        let _ = kernel_name;
        "GNU/Linux".to_string()
    }
    #[cfg(target_os = "android")]
    {
        let _ = kernel_name;
        "Android".to_string()
    }
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    {
        if kernel_name.is_empty() {
            std::env::consts::OS.to_string()
        } else {
            kernel_name.to_string()
        }
    }
}

#[cfg(unix)]
fn read_system_info() -> Result<SystemInfo, String> {
    let uts = nix::sys::utsname::uname()
        .map_err(|error| format!("could not read system information: {}", error))?;
    let field = |value: &std::ffi::OsStr| value.to_string_lossy().into_owned();
    let kernel_name = field(uts.sysname());
    let nodename = field(uts.nodename());
    let kernel_release = field(uts.release());
    let kernel_version = field(uts.version());
    let machine = field(uts.machine());
    let processor = known_field(&machine);
    let hardware_platform = known_field(&machine);
    let operating_system = operating_system_name(&kernel_name);
    Ok(SystemInfo {
        kernel_name,
        nodename,
        kernel_release,
        kernel_version,
        machine,
        processor,
        hardware_platform,
        operating_system,
    })
}

#[cfg(windows)]
fn read_system_info() -> Result<SystemInfo, String> {
    let kernel_name = sysinfo::System::name().unwrap_or_else(|_| "Windows".to_string());
    let nodename = sysinfo::System::host_name().unwrap_or_else(|_| "localhost".to_string());
    let kernel_release =
        sysinfo::System::kernel_version().unwrap_or_else(|_| "unknown".to_string());
    let kernel_version = sysinfo::System::long_os_version().unwrap_or_else(|_| kernel_name.clone());
    let architecture = sysinfo::System::cpu_arch();
    let machine = if architecture.is_empty() {
        std::env::consts::ARCH.to_string()
    } else {
        architecture
    };
    let processor = known_field(&machine);
    let hardware_platform = known_field(&machine);
    let operating_system = kernel_name.clone();
    Ok(SystemInfo {
        kernel_name,
        nodename,
        kernel_release,
        kernel_version,
        machine,
        processor,
        hardware_platform,
        operating_system,
    })
}

#[cfg(not(any(unix, windows)))]
fn read_system_info() -> Result<SystemInfo, String> {
    let kernel_name = std::env::consts::OS.to_string();
    let machine = std::env::consts::ARCH.to_string();
    let processor = known_field(&machine);
    let hardware_platform = known_field(&machine);
    Ok(SystemInfo {
        operating_system: kernel_name.clone(),
        kernel_name,
        nodename: "localhost".to_string(),
        kernel_release: String::new(),
        kernel_version: String::new(),
        machine,
        processor,
        hardware_platform,
    })
}

pub fn info_runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    let action = match parse_args(args) {
        Ok(action) => action,
        Err(message) => {
            errln!("cerf: sys.info: {}", message);
            return (ExecutionResult::KeepRunning, 2);
        }
    };

    let output = match action {
        Action::Help => COMMAND_INFO_INFO.usage.to_string(),
        Action::Version => format!("sys.info (cerf) {}", env!("CARGO_PKG_VERSION")),
        Action::Info(selection) => match read_system_info() {
            Ok(info) => info.render(selection),
            Err(message) => {
                errln!("cerf: sys.info: {}", message);
                return (ExecutionResult::KeepRunning, 1);
            }
        },
    };
    write_output(&output)
}

fn write_output(output: &str) -> (ExecutionResult, i32) {
    use std::io::Write as _;

    let mut stdout = std::io::stdout().lock();
    if let Err(error) = writeln!(stdout, "{}", output) {
        errln!("cerf: sys.info: write error: {}", error);
        return (ExecutionResult::KeepRunning, 1);
    }
    (ExecutionResult::KeepRunning, 0)
}

pub fn exec_runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    // POSIX: `exec` with no operands is a no-op, not a request to exit.
    if args.is_empty() {
        return (ExecutionResult::KeepRunning, 0);
    }

    match exec(args) {
        Ok(code) => (ExecutionResult::Exit, code),
        Err(e) => {
            errln!("{}", e);
            (ExecutionResult::KeepRunning, 1)
        }
    }
}
use std::process::Command;

use crate::engine::path::{expand_home, find_executable};

pub fn clear() -> i32 {
    use std::io::Write;
    let stdout = std::io::stdout();
    let mut out = stdout.lock();
    let result = out
        .write_all(b"\x1B[2J\x1B[3J\x1B[H")
        .and_then(|()| out.flush());
    match result {
        Ok(()) => 0,
        Err(error) => crate::shellio::stdout_exit_for("sys.clear", &error),
    }
}

/// Run the `exec` built-in.
///
/// Replaces the current shell process with the given command.
/// - On **Unix** this calls `execvp` and never returns on success.
/// - On **Windows** there is no real `exec`, so we spawn the process, wait for
///   it, and return its exit code; the caller should exit the shell.
///
/// If no command is given, `exec` is a no-op (returns success).
pub fn exec(args: &[String]) -> Result<i32, String> {
    if args.is_empty() {
        // No command — just succeed (POSIX: `exec` with no args is a no-op).
        return Ok(0);
    }

    let cmd_name = &args[0];
    let cmd_args = &args[1..];

    let resolved: PathBuf = find_executable(cmd_name).unwrap_or_else(|| expand_home(cmd_name));

    // ── Unix: true exec (replaces the process image) ─────────────────
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;

        // Ignored dispositions survive `exec`, so an interactive shell would
        // otherwise hand SIGINT/SIGQUIT/SIGTSTP/etc. over as ignored.
        crate::signals::restore_default();
        let err = Command::new(&resolved).args(cmd_args).exec(); // never returns on success

        // `exec` failed: restore the shell's own handlers before continuing.
        crate::signals::init();
        Err(format!("cerf: exec: {}: {}", cmd_name, err))
    }

    // ── Windows: spawn + exit (best-effort emulation) ────────────────
    #[cfg(windows)]
    {
        let is_batch = resolved.extension().is_some_and(|e| {
            let e = e.to_string_lossy().to_lowercase();
            e == "cmd" || e == "bat"
        });

        let mut command = if is_batch {
            let mut c = Command::new("cmd");
            c.arg("/c").arg(&resolved);
            c
        } else {
            Command::new(&resolved)
        };

        command.args(cmd_args);
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NEW_PROCESS_GROUP);
        }

        match command.spawn() {
            Ok(mut child) => {
                crate::FG_JOB.store(child.id() as usize, std::sync::atomic::Ordering::Relaxed);
                let code = child.wait().map(|s| s.code().unwrap_or(1)).unwrap_or(1);
                crate::FG_JOB.store(0, std::sync::atomic::Ordering::Relaxed);
                Ok(code)
            }
            Err(e) => {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Err(format!("cerf: exec: {}: command not found", cmd_name))
                } else {
                    Err(format!("cerf: exec: {}: {}", cmd_name, e))
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn sample() -> SystemInfo {
        SystemInfo {
            kernel_name: "Linux".to_string(),
            nodename: "host".to_string(),
            kernel_release: "6.8.0".to_string(),
            kernel_version: "#1 SMP".to_string(),
            machine: "x86_64".to_string(),
            processor: Some("x86_64".to_string()),
            hardware_platform: Some("x86_64".to_string()),
            operating_system: "GNU/Linux".to_string(),
        }
    }

    fn render(values: &[&str]) -> String {
        let Action::Info(selection) = parse_args(&args(values)).expect("valid options") else {
            panic!("expected system information selection");
        };
        sample().render(selection)
    }

    #[test]
    fn default_output_is_the_kernel_name() {
        assert_eq!(render(&[]), "Linux");
        assert_eq!(render(&["--"]), "Linux");
    }

    #[test]
    fn flags_are_combined_and_rendered_in_canonical_order() {
        assert_eq!(render(&["-r", "-s"]), "Linux 6.8.0");
        assert_eq!(render(&["-snrm"]), "Linux host 6.8.0 x86_64");
        assert_eq!(
            render(&["-a"]),
            "Linux host 6.8.0 #1 SMP x86_64 x86_64 x86_64 GNU/Linux"
        );
        assert_eq!(
            render(&["--operating-system", "--machine", "--kernel-name"]),
            "Linux x86_64 GNU/Linux"
        );
        assert_eq!(render(&["-a", "-s"]), render(&["-a"]));
    }

    #[test]
    fn all_omits_unknown_processor_and_platform_fields() {
        let mut info = sample();
        info.processor = None;
        info.hardware_platform = None;
        let Action::Info(selection) = parse_args(&args(&["-a"])).expect("valid options") else {
            panic!("expected system information selection");
        };
        assert_eq!(
            info.render(selection),
            "Linux host 6.8.0 #1 SMP x86_64 GNU/Linux"
        );
    }

    #[test]
    fn help_and_version_are_recognized() {
        assert_eq!(parse_args(&args(&["--help"])), Ok(Action::Help));
        assert_eq!(parse_args(&args(&["--version"])), Ok(Action::Version));
    }

    #[test]
    fn invalid_options_and_operands_are_rejected() {
        assert!(parse_args(&args(&["-z"])).is_err());
        assert!(parse_args(&args(&["-sz"])).is_err());
        assert!(parse_args(&args(&["--bogus"])).is_err());
        assert!(parse_args(&args(&["operand"])).is_err());
        assert!(parse_args(&args(&["--", "-s"])).is_err());
    }
}
