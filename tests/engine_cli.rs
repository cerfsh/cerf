use std::process::Command;

fn cerf() -> Command {
    Command::new(env!("CARGO_BIN_EXE_cerf"))
}

#[cfg(target_os = "linux")]
#[test]
fn script_mode_runs_external_commands_on_a_terminal() {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    // util-linux `script` gives the child a controlling terminal so the job
    // control path is exercised. Skip where it is unavailable or incompatible.
    let version = match Command::new("script").arg("--version").output() {
        Ok(output) => output,
        Err(_) => return,
    };
    if !String::from_utf8_lossy(&version.stdout).contains("util-linux") {
        return;
    }

    let mut child = Command::new("script")
        .args(["-qec", "$CERF -c '/bin/echo hi | /bin/cat'", "/dev/null"])
        .env("CERF", env!("CARGO_BIN_EXE_cerf"))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn script");

    // Watchdog: a regression stops the child with SIGTTOU and blocks forever.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().expect("wait for script") {
            assert!(status.success(), "script exited with {status:?}");
            return;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("cerf -c hung on an external command with a controlling terminal");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn script_mode_propagates_builtin_status() {
    let output = cerf()
        .args(["-c", "net.fetch file:///etc/passwd"])
        .output()
        .expect("run cerf");

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("http"),
        "stderr was {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn isolated_builtin_receives_stdout_redirect() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("fetch.out");
    let command = format!("net.fetch file:///etc/passwd > '{}'", path.display());

    let output = cerf().args(["-c", &command]).output().expect("run cerf");

    assert_eq!(output.status.code(), Some(1));
    assert!(
        path.exists(),
        "the engine should open the redirect before launching the isolated command"
    );
    assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 0);
}

#[test]
fn wrapped_isolated_builtin_receives_stdout_redirect() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("wrapped.out");
    let command = format!(
        "sys.builtin net.fetch file:///etc/passwd > '{}'",
        path.display()
    );

    let output = cerf().args(["-c", &command]).output().expect("run cerf");

    assert_eq!(output.status.code(), Some(1));
    assert!(path.exists(), "wrapped command should receive the redirect");
    assert_eq!(std::fs::metadata(&path).expect("metadata").len(), 0);
}

#[test]
fn empty_and_comment_scripts_succeed_but_syntax_errors_fail() {
    for script in ["", "   ", "# comment", "# one\n  # two\n"] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), Some(0), "script was {script:?}");
    }

    // A leading comment must not swallow the command lines after it.
    let output = cerf()
        .args(["-c", "# comment\necho hi"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hi\n");

    let output = cerf()
        .args(["-c", "# comment\n|"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(2));

    let output = cerf().args(["-c", "|"]).output().expect("run cerf");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn pipeline_status_uses_last_builtin() {
    let output = cerf()
        .args(["-c", "io.echo hello | test.false"])
        .output()
        .expect("run cerf");

    assert_eq!(output.status.code(), Some(1));
}

#[test]
fn all_network_commands_are_registered() {
    for name in [
        "net.fetch",
        "net.req",
        "net.wfp",
        "net.http",
        "net.listen",
        "net.ports",
        "net.whoami",
        "net.ip",
        "net.dns",
        "net.tunnel",
        "net.socket",
    ] {
        let output = cerf()
            .args(["-c", &format!("sys.type {name}")])
            .output()
            .expect("run cerf");
        assert_eq!(output.status.code(), Some(0), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("is a shell builtin"),
            "{name}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn all_path_commands_are_registered() {
    for name in [
        "path.join",
        "path.base",
        "path.dir",
        "path.ext",
        "path.abs",
        "path.rel",
    ] {
        let output = cerf()
            .args(["-c", &format!("sys.type {name}")])
            .output()
            .expect("run cerf");
        assert_eq!(output.status.code(), Some(0), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("is a shell builtin"),
            "{name}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn system_info_command_is_registered_with_uname_alias() {
    let builtin = cerf()
        .args(["-c", "sys.type sys.info"])
        .output()
        .expect("run cerf");
    assert_eq!(builtin.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&builtin.stdout).contains("is a shell builtin"),
        "{}",
        String::from_utf8_lossy(&builtin.stdout)
    );

    let alias = cerf()
        .args(["-c", "sys.type uname"])
        .output()
        .expect("run cerf");
    assert_eq!(alias.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&alias.stdout).contains("is aliased to `sys.info`"),
        "{}",
        String::from_utf8_lossy(&alias.stdout)
    );
}

#[test]
fn system_info_reports_fields_and_rejects_bad_arguments() {
    let run = |script: &str| cerf().args(["-c", script]).output().expect("run cerf");
    let text = |output: &std::process::Output| {
        String::from_utf8_lossy(&output.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string()
    };

    let default = run("sys.info");
    assert_eq!(default.status.code(), Some(0), "{default:?}");
    assert_eq!(text(&default), text(&run("sys.info -s")));

    let fields =
        ["-s", "-n", "-r", "-v", "-m"].map(|flag| text(&run(&format!("sys.info {}", flag))));
    assert!(fields.iter().all(|field| !field.is_empty()));
    let combined = run("sys.info -snrvm");
    assert_eq!(combined.status.code(), Some(0), "{combined:?}");
    assert_eq!(text(&combined), fields.join(" "));

    for script in ["sys.info --bogus", "sys.info -z", "sys.info operand"] {
        let output = run(script);
        assert_eq!(output.status.code(), Some(2), "{script}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("cerf: sys.info:"),
            "{script}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let help = run("sys.info --help");
    assert_eq!(help.status.code(), Some(0), "{help:?}");
    assert!(String::from_utf8_lossy(&help.stdout).contains("--kernel-name"));

    let version = run("sys.info --version");
    assert_eq!(version.status.code(), Some(0), "{version:?}");
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("sys.info (cerf) "));
}

#[cfg(target_os = "linux")]
#[test]
fn system_info_matches_gnu_uname_output_on_linux() {
    // GNU uname may report "unknown" for -p and -i even though cerf derives
    // those fields from the machine name, so compare only the portable fields
    // here. The derived fields get their own assertions below.
    let selections = [
        vec![],
        vec!["-s"],
        vec!["-n"],
        vec!["-r"],
        vec!["-v"],
        vec!["-m"],
        vec!["-o"],
        vec!["-r", "-s"],
        vec!["-snrvmo"],
    ];

    for flags in selections {
        let Ok(expected) = Command::new("uname").args(&flags).output() else {
            return;
        };
        assert!(expected.status.success(), "uname {flags:?} failed");
        let script = if flags.is_empty() {
            "sys.info".to_string()
        } else {
            format!("sys.info {}", flags.join(" "))
        };
        let output = cerf().args(["-c", &script]).output().expect("run cerf");
        assert_eq!(
            output.stdout,
            expected.stdout,
            "{script}: stderr was {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(0), "{script}");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn system_info_derives_processor_and_platform_from_machine() {
    let run = |script: &str| cerf().args(["-c", script]).output().expect("run cerf");
    let machine = run("sys.info -m");
    assert_eq!(machine.status.code(), Some(0));
    for flag in ["-p", "-i"] {
        let field = run(&format!("sys.info {flag}"));
        assert_eq!(field.status.code(), Some(0), "{flag}");
        assert_eq!(field.stdout, machine.stdout, "{flag}");
    }

    let all = run("sys.info -a");
    assert_eq!(all.status.code(), Some(0));
    let mut machine = machine.stdout;
    assert_eq!(machine.pop(), Some(b'\n'));
    let machine = String::from_utf8(machine).expect("UTF-8 machine name");
    // Build the expected line from the portable fields instead of assuming
    // that GNU uname also derives -p and -i from the machine name.
    let portable = run("sys.info -snrvm");
    assert_eq!(portable.status.code(), Some(0));
    let mut line = String::from_utf8(portable.stdout).expect("UTF-8 system fields");
    assert_eq!(line.pop(), Some('\n'));
    assert_eq!(
        String::from_utf8(all.stdout).expect("UTF-8 all fields"),
        format!("{line} {machine} {machine} GNU/Linux\n")
    );
}

#[test]
fn system_which_command_is_registered_with_which_alias() {
    let builtin = cerf()
        .args(["-c", "sys.type sys.which"])
        .output()
        .expect("run cerf");
    assert_eq!(builtin.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&builtin.stdout).contains("is a shell builtin"),
        "{}",
        String::from_utf8_lossy(&builtin.stdout)
    );

    let alias = cerf()
        .args(["-c", "sys.type which"])
        .output()
        .expect("run cerf");
    assert_eq!(alias.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&alias.stdout).contains("is aliased to `sys.which`"),
        "{}",
        String::from_utf8_lossy(&alias.stdout)
    );
}

#[test]
fn system_which_reports_usage_errors_help_and_version() {
    let run = |script: &str| cerf().args(["-c", script]).output().expect("run cerf");

    for script in [
        "sys.which",
        "sys.which -a",
        "sys.which -s",
        "sys.which --",
        "sys.which --bogus sh",
        "sys.which -z sh",
        "sys.which -az sh",
        "which -z sh",
    ] {
        let output = run(script);
        assert_eq!(output.status.code(), Some(2), "{script}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("cerf: sys.which:"),
            "{script}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    let help = run("sys.which --help");
    assert_eq!(help.status.code(), Some(0), "{help:?}");
    assert!(String::from_utf8_lossy(&help.stdout).contains("--silent"));

    let version = run("sys.which --version");
    assert_eq!(version.status.code(), Some(0), "{version:?}");
    assert!(String::from_utf8_lossy(&version.stdout).starts_with("sys.which (cerf) "));
}

#[cfg(unix)]
#[test]
fn system_which_resolves_executables_flags_redirects_and_unexported_path() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("temporary directory");
    let dir_a = directory.path().join("a");
    let dir_b = directory.path().join("b");
    let dir_c = directory.path().join("c");
    std::fs::create_dir_all(&dir_a).expect("mkdir a");
    std::fs::create_dir_all(&dir_b).expect("mkdir b");
    std::fs::create_dir_all(&dir_c).expect("mkdir c");

    // Non-executable file and directory in dir_a must be skipped.
    std::fs::write(dir_a.join("tool"), "not executable\n").expect("write nonexec");
    std::fs::create_dir(dir_a.join("dir_as_cmd")).expect("mkdir dir_as_cmd");

    let tool_b = dir_b.join("tool");
    let tool_c = dir_c.join("tool");
    let dash_cmd = dir_b.join("-dash");
    let second_cmd = dir_b.join("other");
    for file in [&tool_b, &tool_c, &dash_cmd, &second_cmd] {
        std::fs::write(file, "#!/bin/sh\necho ok\n").expect("write executable");
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }

    let path_env = format!(
        "{}:{}:{}",
        dir_a.display(),
        dir_b.display(),
        dir_c.display()
    );

    // Default resolves first executable via alias and builtin.
    for cmd in ["which tool", "sys.which tool"] {
        let out = cerf()
            .args(["-c", cmd])
            .env("PATH", &path_env)
            .output()
            .expect("run cerf");
        assert_eq!(out.status.code(), Some(0), "{cmd}: {out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("{}\n", tool_b.display())
        );
        assert!(out.stderr.is_empty());
    }

    // `-a` and `--all` print all matching executables in PATH order.
    for flag in ["-a", "--all"] {
        let out = cerf()
            .args(["-c", &format!("which {flag} tool")])
            .env("PATH", &path_env)
            .output()
            .expect("run cerf");
        assert_eq!(out.status.code(), Some(0), "{flag}: {out:?}");
        assert_eq!(
            String::from_utf8_lossy(&out.stdout),
            format!("{}\n{}\n", tool_b.display(), tool_c.display())
        );
    }

    // `-s` / `--silent` / `-as` / `-sa` print nothing and reflect status.
    for flag in ["-s", "--silent", "-as", "-sa"] {
        let found = cerf()
            .args(["-c", &format!("which {flag} tool other")])
            .env("PATH", &path_env)
            .output()
            .expect("run cerf");
        assert_eq!(found.status.code(), Some(0), "{flag}: {found:?}");
        assert!(found.stdout.is_empty());
        assert!(found.stderr.is_empty());

        let missing = cerf()
            .args(["-c", &format!("which {flag} tool missing")])
            .env("PATH", &path_env)
            .output()
            .expect("run cerf");
        assert_eq!(missing.status.code(), Some(1), "{flag}: {missing:?}");
        assert!(missing.stdout.is_empty());
        assert!(missing.stderr.is_empty());
    }

    // Mixed found and missing operands print found ones and exit 1.
    let mixed = cerf()
        .args(["-c", "which tool missing_cmd other dir_as_cmd"])
        .env("PATH", &path_env)
        .output()
        .expect("run cerf");
    assert_eq!(mixed.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&mixed.stdout),
        format!("{}\n{}\n", tool_b.display(), second_cmd.display())
    );
    assert!(mixed.stderr.is_empty());

    // Options stop after `--` or the first operand.
    let dash_operand = cerf()
        .args(["-c", "which -- -dash"])
        .env("PATH", &path_env)
        .output()
        .expect("run cerf");
    assert_eq!(dash_operand.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&dash_operand.stdout),
        format!("{}\n", dash_cmd.display())
    );

    let flag_after_operand = cerf()
        .args(["-c", "which tool -a"])
        .env("PATH", &path_env)
        .output()
        .expect("run cerf");
    assert_eq!(flag_after_operand.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&flag_after_operand.stdout),
        format!("{}\n", tool_b.display())
    );

    // Direct path works even when PATH is empty; bare command does not match with PATH="".
    let direct = cerf()
        .args(["-c", "PATH=''; which ./tool"])
        .current_dir(&dir_b)
        .output()
        .expect("run cerf");
    assert_eq!(direct.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&direct.stdout), "./tool\n");

    let empty_path_bare = cerf()
        .args(["-c", "PATH=''; which tool"])
        .current_dir(&dir_b)
        .output()
        .expect("run cerf");
    assert_eq!(empty_path_bare.status.code(), Some(1));
    assert!(empty_path_bare.stdout.is_empty());

    // Leading colon in PATH searches `.` and renders `./cmd`.
    let leading_colon = cerf()
        .args(["-c", &format!("PATH=':{}'; which tool", dir_c.display())])
        .current_dir(&dir_b)
        .output()
        .expect("run cerf");
    assert_eq!(leading_colon.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&leading_colon.stdout), "./tool\n");

    // Unexported shell PATH is respected by `sys.which`.
    let unexported = cerf()
        .args([
            "-c",
            &format!("unset PATH; PATH='{}'; which tool", dir_c.display()),
        ])
        .output()
        .expect("run cerf");
    assert_eq!(unexported.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&unexported.stdout),
        format!("{}\n", tool_c.display())
    );

    // Redirects, pipelines, and command substitution work cleanly.
    let out_file = directory.path().join("which.out");
    let scripted = cerf()
        .args([
            "-c",
            &format!(
                "which tool > '{}'; which tool | str.trim; io.echo \"$(which other)\"",
                out_file.display()
            ),
        ])
        .env("PATH", &path_env)
        .output()
        .expect("run cerf");
    assert_eq!(scripted.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(&out_file).expect("read redirect"),
        format!("{}\n", tool_b.display())
    );
    assert_eq!(
        String::from_utf8_lossy(&scripted.stdout),
        format!("{}\n{}\n", tool_b.display(), second_cmd.display())
    );
}

#[cfg(target_os = "linux")]
#[test]
fn system_which_matches_linux_which_output() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("temporary directory");
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    std::fs::create_dir(&first).expect("mkdir first");
    std::fs::create_dir(&second).expect("mkdir second");

    let alpha_1 = first.join("alpha");
    let alpha_2 = second.join("alpha");
    let beta = second.join("beta");
    for file in [&alpha_1, &alpha_2, &beta] {
        std::fs::write(file, "#!/bin/sh\n").expect("write");
        std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    }
    let path_env = format!("{}:{}", first.display(), second.display());

    let cases: &[&[&str]] = &[
        &["alpha"],
        &["-a", "alpha"],
        &["-s", "alpha"],
        &["-as", "alpha"],
        &["missing"],
        &["-s", "missing"],
        &["alpha", "missing", "beta"],
        &["-a", "alpha", "beta"],
        &["/bin/sh"],
        &["alpha", "-a"],
    ];

    for args in cases {
        let Ok(expected) = Command::new("/usr/bin/which")
            .args(*args)
            .env("PATH", &path_env)
            .output()
        else {
            return;
        };

        let script = format!("sys.which {}", args.join(" "));
        let actual = cerf()
            .args(["-c", &script])
            .env("PATH", &path_env)
            .output()
            .expect("run cerf");
        assert_eq!(actual.status.code(), expected.status.code(), "{script}");
        assert_eq!(actual.stdout, expected.stdout, "{script}");
        assert_eq!(actual.stderr, expected.stderr, "{script}");
    }
}

#[test]
fn path_commands_return_components_and_relative_paths() {
    let output = cerf()
        .args([
            "-c",
            "path.join base child/../file; path.base alpha/beta.tar.gz; path.dir alpha/beta.tar.gz; path.ext alpha/beta.tar.gz; path.ext .profile; path.rel alpha/beta alpha/gamma; path.rel alpha/beta",
        ])
        .output()
        .expect("run cerf");

    let expected = [
        std::path::PathBuf::from("base")
            .join("file")
            .display()
            .to_string(),
        "beta.tar.gz".to_string(),
        "alpha".to_string(),
        "gz".to_string(),
        String::new(),
        std::path::PathBuf::from("..")
            .join("beta")
            .display()
            .to_string(),
        std::path::PathBuf::from("alpha")
            .join("beta")
            .display()
            .to_string(),
    ]
    .join("\n");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{expected}\n")
    );
}

#[test]
fn path_abs_normalizes_and_safe_join_rejects_escape() {
    let output = cerf()
        .args(["-c", "path.abs alpha/../beta"])
        .output()
        .expect("run cerf");
    let expected = std::env::current_dir()
        .expect("current directory")
        .join("beta")
        .display()
        .to_string();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        format!("{expected}\n")
    );

    let output = cerf()
        .args(["-c", "path.join base ../outside"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&output.stderr).contains("escapes its base"));
}

#[test]
fn path_builtins_work_in_pipelines_and_redirects() {
    let output = cerf()
        .args(["-c", "path.base alpha/beta | str.trim"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "beta\n");

    let directory = tempfile::tempdir().expect("temporary directory");
    let redirected = directory.path().join("absolute.txt");
    let command = format!("path.abs alpha/../beta > '{}'", redirected.display());
    let output = cerf().args(["-c", &command]).output().expect("run cerf");
    let expected = std::env::current_dir()
        .expect("current directory")
        .join("beta")
        .display()
        .to_string();
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(redirected).expect("redirected output"),
        format!("{expected}\n")
    );
}

#[test]
fn net_req_sends_a_body_through_the_isolated_builtin() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc;
    use std::time::Duration;

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind test server");
    let address = listener.local_addr().expect("server address");
    let (sender, receiver) = mpsc::channel();

    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("accept request");
        stream
            .set_read_timeout(Some(Duration::from_secs(10)))
            .expect("read timeout");
        let mut request = Vec::new();
        let mut buffer = [0_u8; 4096];
        loop {
            let length = stream.read(&mut buffer).expect("read request");
            if length == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..length]);
            let Some(headers_end) = request
                .windows(4)
                .position(|window| window == b"\r\n\r\n")
                .map(|position| position + 4)
            else {
                continue;
            };
            let headers = String::from_utf8_lossy(&request[..headers_end]).to_ascii_lowercase();
            let content_length = headers
                .lines()
                .find_map(|line| line.strip_prefix("content-length:").map(str::trim))
                .and_then(|value| value.parse::<usize>().ok())
                .unwrap_or(0);
            if request.len() >= headers_end + content_length {
                break;
            }
        }
        let _ = sender.send(String::from_utf8_lossy(&request).into_owned());
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 5\r\nConnection: close\r\n\r\nhello")
            .expect("write response");
    });

    let output = cerf()
        .args(["-c", &format!("net.req -d 'a=1' http://{address}/submit")])
        .output()
        .expect("run cerf");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hello");

    let request = receiver.recv().expect("captured request");
    let lower = request.to_ascii_lowercase();
    assert!(
        lower.starts_with("post /submit http/1.1\r\n"),
        "request was {request:?}"
    );
    assert!(lower.contains("content-type: application/x-www-form-urlencoded"));
    assert!(request.ends_with("a=1"), "request was {request:?}");
    server.join().expect("join test server");
}

#[test]
fn net_ports_lists_a_local_listener() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind listener");
    let port = listener.local_addr().expect("listener address").port();

    let output = cerf()
        .args([
            "-c",
            &format!("net.ports --proto tcp --port {port} --listen --no-header"),
        ])
        .output()
        .expect("run cerf");

    assert_eq!(
        output.status.code(),
        Some(0),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    let prefix = format!("tcp\t127.0.0.1:{port}\t-\tLISTEN\t");
    assert!(
        stdout.lines().any(|line| line.starts_with(&prefix)),
        "stdout was {stdout:?}"
    );
}

#[test]
fn background_builtin_starts_one_tracked_process() {
    let output = cerf()
        .args(["-c", "test.true &"])
        .output()
        .expect("run cerf");

    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(
        stdout
            .lines()
            .filter(|line| line.starts_with("[1] "))
            .count(),
        1,
        "stdout was {stdout:?}"
    );
}

#[test]
fn background_builtin_restores_explicit_prefix_assignments() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let script = directory.path().join("variables.cerf");
    std::fs::write(
        &script,
        "io.echo \"$CERF_TEST_OVERRIDE:$CERF_TEST_UNRELATED:$CERF_TEST_NEW\"",
    )
    .expect("write script");

    let command = format!(
        "CERF_TEST_OVERRIDE=original; CERF_TEST_UNRELATED=local; \
         CERF_TEST_OVERRIDE=prefix CERF_TEST_NEW=new env.source '{}' &",
        script.display()
    );
    let output = cerf()
        .env("CERF_TEST_UNRELATED", "inherited")
        .args(["-c", &command])
        .output()
        .expect("run cerf");

    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .any(|line| line == "prefix:local:new"),
        "{output:?}"
    );
}

#[cfg(unix)]
#[test]
fn background_builtin_requires_a_snapshot_before_launch() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let output = cerf()
        .env("TMPDIR", directory.path().join("missing"))
        .args(["-c", "io.echo should-not-run &"])
        .output()
        .expect("run cerf");

    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty(), "{output:?}");
    assert!(String::from_utf8_lossy(&output.stderr).contains("could not write state snapshot"));
}

#[cfg(unix)]
#[test]
fn background_builtin_cleans_snapshot_after_launch_failure() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let snapshots = directory.path().join("snapshots");
    std::fs::create_dir(&snapshots).expect("create snapshot directory");

    let output = cerf()
        .env("TMPDIR", &snapshots)
        .args(["-c", "test.true < missing-input &"])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(std::fs::read_dir(&snapshots).unwrap().count(), 0);

    // A NUL in a prefix value makes Command::spawn fail. Source the script
    // from disk because process arguments cannot contain NULs either.
    let script = directory.path().join("spawn-failure.cerf");
    std::fs::write(&script, "CERF_TEST_VALUE='invalid\0value' test.true &").expect("write script");
    let output = cerf()
        .env("TMPDIR", &snapshots)
        .args(["--internal-builtin", "env.source"])
        .arg(script)
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(127), "{output:?}");
    assert_eq!(std::fs::read_dir(&snapshots).unwrap().count(), 0);

    let output = cerf()
        .env("TMPDIR", &snapshots)
        .args(["-c", "test.true &"])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(std::fs::read_dir(&snapshots).unwrap().count(), 0);
}

#[cfg(unix)]
#[test]
fn internal_builtin_waits_only_for_foreground_processes() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let script = directory.path().join("jobs.cerf");
    std::fs::write(
        &script,
        "/bin/sh -c 'for i in 1 2 3 4 5 6 7 8 9 10; do \
         if test -f ready; then echo background; exit; fi; sleep 0.1; done; echo blocked' &\n\
         /bin/sh -c 'echo foreground; touch ready; exit 7'",
    )
    .expect("write script");
    let output = cerf()
        .args(["--internal-builtin", "env.source"])
        .arg(script)
        .current_dir(directory.path())
        .output()
        .expect("run cerf");

    assert_eq!(output.status.code(), Some(7));
    // Background jobs are registered in job-control-less children now, so
    // ignore their `[1] ...` job lines when checking the command output.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let messages: Vec<_> = stdout
        .lines()
        .filter(|line| !line.starts_with("[1] "))
        .collect();
    assert_eq!(
        messages,
        ["foreground", "background"],
        "stdout was {stdout:?}"
    );
}

#[test]
#[cfg(unix)]
fn background_command_inside_isolated_builtin_is_registered() {
    // `sys.eval` runs isolated; the `test.true &` it evaluates must be
    // registered as a job in the isolated child (printing `[1] pid`) and
    // return asynchronously, not be silently reaped in the foreground.
    let output = cerf()
        .args(["-c", "sys.eval 'test.true &' &"])
        .output()
        .expect("run cerf");

    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let registrations = stdout
        .lines()
        .filter_map(|line| line.strip_prefix("[1] "))
        .filter(|rest| {
            rest.split_whitespace()
                .next()
                .is_some_and(|pid| pid.parse::<u32>().is_ok())
        })
        .count();
    assert_eq!(
        registrations, 2,
        "both the outer shell and the isolated builtin should register a background job; stdout was {stdout:?}"
    );
}

#[test]
fn builtin_stdout_redirect_writes_the_file() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("echo.out");
    let command = format!("echo hi > '{}'", path.display());

    let output = cerf().args(["-c", &command]).output().expect("run cerf");

    assert!(output.status.success(), "{output:?}");
    assert!(output.stdout.is_empty(), "output leaked: {output:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "hi\n");
}

#[test]
fn builtin_stdin_redirect_is_read() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("input.txt");
    std::fs::write(&path, "fileline\n").expect("write input");
    let command = format!("read x < '{}'; io.echo \"x=$x\"", path.display());

    let output = cerf().args(["-c", &command]).output().expect("run cerf");

    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "x=fileline\n");
}

#[test]
fn redirected_block_keeps_each_command_separate() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("block.out");
    let command = format!(
        "if true {{ io.echo one; io.echo two }} > '{}'",
        path.display()
    );

    let output = cerf().args(["-c", &command]).output().expect("run cerf");

    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "one\ntwo\n");
}

#[test]
fn break_and_continue_control_their_loop() {
    let output = cerf()
        .args(["-c", "for x in a b c { io.echo $x; break }"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a\n");

    let output = cerf()
        .args(["-c", "for x in a b c { continue; io.echo $x }"])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert!(output.stdout.is_empty(), "{output:?}");

    let output = cerf()
        .args(["-c", "while true { break }"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
}

#[cfg(unix)]
#[test]
fn wait_blocks_for_jobs_and_reports_status() {
    use std::time::{Duration, Instant};

    let started = Instant::now();
    let output = cerf()
        .args(["-c", "/bin/sh -c 'sleep 0.3' & wait"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert!(
        started.elapsed() >= Duration::from_millis(250),
        "wait returned before the job finished"
    );

    let output = cerf()
        .args(["-c", "/bin/sh -c 'exit 7' & wait %1"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(7), "{output:?}");

    let output = cerf()
        .args(["-c", "wait 999999"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(127), "{output:?}");
}

#[test]
fn bracket_and_one_argument_test_forms_follow_posix() {
    for (script, expected) in [
        ("[ 1 = 1 ]", Some(0)),
        ("[ ]", Some(1)),
        ("test !", Some(0)),
        ("test -n", Some(0)),
        ("test -f = -f", Some(0)),
        ("test -n value", Some(0)),
        ("test -z value", Some(1)),
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), expected, "script was {script:?}");
    }

    // `/etc/passwd` exists only on Unix, so use an absolute path this test creates.
    let directory = tempfile::tempdir().expect("temporary directory");
    let existing = directory.path().join("existing.txt");
    std::fs::write(&existing, "").expect("write file");
    let output = cerf()
        .args(["-c", &format!("[ -f '{}' ]", existing.display())])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0), "-f on an existing file");

    let output = cerf()
        .args(["-c", "if [ 1 = 1 ] { io.echo yes }"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "yes\n");
}

#[cfg(unix)]
#[test]
fn kill_zero_probes_without_signalling() {
    let mut child = Command::new("sleep")
        .arg("30")
        .spawn()
        .expect("spawn sleep");
    let pid = child.id().to_string();

    let output = cerf()
        .args(["-c", &format!("kill -0 {}", pid)])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    std::thread::sleep(std::time::Duration::from_millis(150));
    assert!(
        child.try_wait().expect("poll child").is_none(),
        "kill -0 terminated the target"
    );

    let output = cerf()
        .args(["-c", &format!("kill -s HUP {}", pid)])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    let status = child.wait().expect("wait for child");
    assert!(
        status.code().is_none(),
        "SIGHUP should terminate the child by signal: {status:?}"
    );

    let output = cerf().args(["-c", "kill %99"]).output().expect("run cerf");
    assert_eq!(output.status.code(), Some(1), "{output:?}");

    let output = cerf().args(["-c", "kill -l"]).output().expect("run cerf");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("TERM"));
}

#[cfg(unix)]
#[test]
fn background_pipeline_uses_first_spawned_pid_as_pgid() {
    // The first pipeline element is assignment-only and produces no process;
    // the job must still record the real child's pid, never pgid 0.
    let output = cerf()
        .args(["-c", "X=1 >/dev/null | /bin/sleep 20 & kill %1"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    let pid = stdout
        .lines()
        .find_map(|line| line.strip_prefix("[1] "))
        .expect("job registration");
    assert_ne!(pid.trim(), "0", "job registered with pgid 0: {stdout:?}");

    // Killing that job must not signal the shell's own process group.
    let output = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "{} -c 'X=1 >/dev/null | /bin/sleep 20 & kill %1'",
            env!("CARGO_BIN_EXE_cerf")
        ))
        .output()
        .expect("run sh");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
}

#[test]
fn cat_reads_stdin_without_operands_and_for_dash() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = cerf()
        .args(["-c", "cat"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"from-stdin\n")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "from-stdin\n");

    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("input.txt");
    std::fs::write(&path, "file\n").expect("write input");
    let command = format!("cat - < '{}'", path.display());
    let output = cerf().args(["-c", &command]).output().expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "file\n");
}

#[test]
fn mapfile_read_error_leaves_unread_pipe_lines_for_later_commands() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = cerf()
        .args([
            "-c",
            "io.mapfile || io.echo failed; io.read x; io.echo \"x=[$x]\"; str.trim",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"\xff\nsecond\n third \n")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"failed\nx=[second]\nthird\n");
}

#[cfg(unix)]
#[test]
fn numbered_cat_write_error_leaves_unread_file_lines_for_later_commands() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("input.txt");
    std::fs::write(&input, b"first\nsecond\nthird\n").expect("write input");
    let (reader, writer) = std::io::pipe().expect("create stdout pipe");
    drop(reader);
    let output = cerf()
        .args([
            "-c",
            "fs.cat -n || io.read x; io.echo \"x=[$x]\" > result.txt",
        ])
        .current_dir(directory.path())
        .stdin(std::fs::File::open(input).expect("open input"))
        .stdout(writer)
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("fs.cat:"),
        "{output:?}"
    );
    let result = std::fs::read_to_string(directory.path().join("result.txt")).expect("read result");
    assert!(result.ends_with("x=[second]\n"), "result was {result:?}");
}

#[test]
fn less_prompt_does_not_consume_following_input() {
    use std::io::Write;
    use std::process::Stdio;

    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("input.txt");
    let output_path = directory.path().join("less.out");
    let contents: String = (0..24).map(|line| format!("line{line}\n")).collect();
    std::fs::write(&path, contents).expect("write input");

    let mut child = cerf()
        .args([
            "-c",
            &format!(
                "fs.less '{}' > '{}'; io.read x; io.echo \"x=[$x]\"",
                path.display(),
                output_path.display()
            ),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"q\nsecond\n")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "x=[second]\n");
}

#[test]
fn glob_does_not_match_dotfiles_unless_asked() {
    let directory = tempfile::tempdir().expect("temporary directory");
    std::fs::write(directory.path().join("a.txt"), "").expect("write a.txt");
    std::fs::write(directory.path().join(".env"), "").expect("write .env");

    let output = cerf()
        .args(["-c", "io.echo *"])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), "a.txt", "stdout was {stdout:?}");

    let output = cerf()
        .args(["-c", "io.echo .*"])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert_eq!(stdout.trim(), ".env", "stdout was {stdout:?}");
}

// ── Regression tests for the medium-severity issue batch ───────────────────

#[test]
fn inline_comments_are_not_arguments() {
    let output = cerf()
        .args(["-c", "io.echo hi # comment"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hi\n");

    // `/etc/passwd` exists only on Unix, so use an absolute path this test creates.
    let directory = tempfile::tempdir().expect("temporary directory");
    let existing = directory.path().join("existing.txt");
    std::fs::write(&existing, "").expect("write file");
    let output = cerf()
        .args(["-c", &format!("test -f '{}' # check", existing.display())])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0), "{output:?}");

    // A `#` inside a word or quotes is literal.
    let output = cerf()
        .args(["-c", "io.echo hi#there"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hi#there\n");

    let output = cerf()
        .args(["-c", "io.echo \"hi # there\""])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hi # there\n");

    let output = cerf()
        .args(["-c", "io.echo one # comment\nio.echo two"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "one\ntwo\n");
}

#[test]
fn read_handles_a_multibyte_ifs_delimiter() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = cerf()
        .args(["-c", "IFS=é\nread a b\nio.echo \"$a|$b\""])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all("xéy\n".as_bytes())
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "x|y\n");
}

#[cfg(unix)]
#[test]
fn touch_updates_timestamps_and_supports_special_files() {
    use std::time::{Duration, UNIX_EPOCH};

    let directory = tempfile::tempdir().expect("temporary directory");
    let file = directory.path().join("f");
    std::fs::write(&file, "x").expect("write file");

    let old = UNIX_EPOCH + Duration::from_secs(946_659_600);
    std::fs::File::open(&file)
        .expect("open file")
        .set_times(
            std::fs::FileTimes::new()
                .set_accessed(old)
                .set_modified(old),
        )
        .expect("set old timestamps");

    let output = cerf()
        .args(["-c", &format!("touch '{}'", file.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    let modified = std::fs::metadata(&file)
        .expect("metadata")
        .modified()
        .expect("mtime");
    assert!(modified > old, "touch did not update the modification time");

    // Directories must work without opening them for writing.
    let dir = directory.path().join("d");
    std::fs::create_dir(&dir).expect("create dir");
    let output = cerf()
        .args(["-c", &format!("touch '{}'", dir.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");

    // A FIFO must not block waiting for a reader.
    let fifo = directory.path().join("p");
    if Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .is_ok_and(|status| status.success())
    {
        let output = Command::new("timeout")
            .arg("5")
            .arg(env!("CARGO_BIN_EXE_cerf"))
            .args(["-c", &format!("touch '{}'", fifo.display())])
            .output();
        if let Ok(output) = output
            && output.status.code() != Some(127)
        {
            assert!(output.status.success(), "{output:?}");
        }
    }
}

#[cfg(unix)]
#[test]
fn rm_removes_dangling_and_directory_symlinks() {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir().expect("temporary directory");
    let dangling = directory.path().join("dangling");
    let real = directory.path().join("realdir");
    let link = directory.path().join("link");
    std::fs::create_dir(&real).expect("create real directory");
    symlink("/nonexistent-cerf-target", &dangling).expect("create dangling link");
    symlink(&real, &link).expect("create directory link");

    let command = format!("rm '{}' '{}'", dangling.display(), link.display());
    let output = cerf().args(["-c", &command]).output().expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert!(std::fs::symlink_metadata(&dangling).is_err());
    assert!(std::fs::symlink_metadata(&link).is_err());
    assert!(real.exists(), "the symlink target must survive");
}

#[cfg(unix)]
#[test]
fn non_utf8_environment_and_arguments_do_not_panic() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let output = cerf()
        .env(
            OsString::from_vec(b"CERF_BAD_VALUE".to_vec()),
            OsString::from_vec(b"\xff\xfe".to_vec()),
        )
        .args(["-c", "io.echo ok"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "ok\n");

    let output = cerf()
        .arg("-c")
        .arg(OsString::from_vec(b"io.echo \xff".to_vec()))
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert!(output.status.code() != Some(101));
}

#[test]
fn partially_quoted_words_are_not_glob_expanded() {
    let directory = tempfile::tempdir().expect("temporary directory");
    std::fs::write(directory.path().join("file[1].txt"), "").expect("write bracket file");
    std::fs::write(directory.path().join("file1.txt"), "").expect("write plain file");

    let output = cerf()
        .args(["-c", "io.echo \"file[1]\".txt"])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim(),
        "file[1].txt"
    );

    let output = cerf()
        .args(["-c", "io.echo \"*\".txt"])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "*.txt");
}

#[cfg(unix)]
#[test]
fn descriptor_redirects_and_duplication_work() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let two = directory.path().join("two.txt");
    let output = cerf()
        .args(["-c", &format!("/bin/echo 2>'{}'", two.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&two).unwrap(), "");

    let all = directory.path().join("all.txt");
    let output = cerf()
        .args([
            "-c",
            &format!(
                "/bin/sh -c 'echo out; echo err >&2' >'{}' 2>&1",
                all.display()
            ),
        ])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&all).unwrap(), "out\nerr\n");

    let first = directory.path().join("first.txt");
    let second = directory.path().join("second.txt");
    let output = cerf()
        .args([
            "-c",
            &format!(
                "/bin/echo hi >'{}' >'{}'",
                first.display(),
                second.display()
            ),
        ])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&first).unwrap(), "");
    assert_eq!(std::fs::read_to_string(&second).unwrap(), "hi\n");
}

#[cfg(unix)]
#[test]
fn home_expansion_does_not_collapse_parent_through_symlinks() {
    use std::os::unix::fs::symlink;

    let directory = tempfile::tempdir().expect("temporary directory");
    std::fs::create_dir_all(directory.path().join("real/sub")).expect("create directories");
    symlink("real/sub", directory.path().join("link")).expect("create symlink");

    let output = cerf()
        .args(["-c", "/bin/echo hi > link/../cerf.txt"])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert!(directory.path().join("real/cerf.txt").exists());
    assert!(!directory.path().join("cerf.txt").exists());
}

#[test]
fn positional_parameters_and_shift_work() {
    let output = cerf()
        .args(["-c", "set -- a b; shift; io.echo \"$1:$#:$*\""])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "b:1:b\n");

    let output = cerf()
        .args(["-c", "set -- a b; io.echo \"$1\""])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a\n");

    let output = cerf()
        .args(["-c", "set -- a b; shift 0; io.echo \"$1:$#\""])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a:2\n");
}

#[test]
fn function_calls_keep_arguments_redirects_and_pipelines() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let out = directory.path().join("out.txt");
    let output = cerf()
        .args([
            "-c",
            &format!("func f {{ io.echo hi }}; f >'{}'", out.display()),
        ])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "hi\n");

    let output = cerf()
        .args(["-c", "func g { io.echo \"$1:$#\" }; g one two"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "one:2\n");

    let output = cerf()
        .args(["-c", "func h { io.echo hi }; h | cat"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hi\n");
}

#[test]
fn prefix_assignments_apply_to_in_process_builtins() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = cerf()
        .args(["-c", "IFS=: read X Y; io.echo \"$X|$Y\""])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"a:b\n")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a|b\n");
}

#[cfg(unix)]
#[test]
fn background_control_flow_blocks_return_immediately() {
    use std::time::{Duration, Instant};

    for script in [
        "if true { /bin/sleep 2 } &",
        "for x in a b { /bin/sleep 2 } &",
        "while true { /bin/sleep 2 } &",
        "loop { /bin/sleep 2 } &",
        "func f { /bin/sleep 2 }; f &",
    ] {
        // A background child inherits stdout and keeps a pipe open until it
        // exits, so `Command::output()` would wait for it. Redirect to a file
        // and watch the shell process itself.
        let directory = tempfile::tempdir().expect("temporary directory");
        let stdout_path = directory.path().join("stdout.txt");
        let stdout = std::fs::File::create(&stdout_path).expect("create stdout file");
        let started = Instant::now();
        let status = cerf()
            .args(["-c", script])
            .stdout(std::process::Stdio::from(stdout))
            .stderr(std::process::Stdio::null())
            .status()
            .expect("run cerf");
        assert!(status.success(), "{script}: {status:?}");
        assert!(
            started.elapsed() < Duration::from_millis(1500),
            "{script}: ran synchronously ({:?})",
            started.elapsed()
        );
        let stdout = std::fs::read_to_string(&stdout_path).expect("read stdout");
        assert!(
            stdout.contains("[1] "),
            "{script}: no job registration: {stdout:?}"
        );
    }
}

#[test]
fn readonly_and_export_attributes_are_consistent() {
    let output = cerf()
        .args(["-c", "declare -r R=1"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");

    let output = cerf()
        .args(["-c", "declare -r R=1; R=2; io.echo $R"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("readonly"));

    let output = cerf()
        .args(["-c", "declare -r R=1; unset R; io.echo $R"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n");
    assert!(String::from_utf8_lossy(&output.stderr).contains("readonly"));

    // A lone readonly assignment is a failing command.
    let output = cerf()
        .args(["-c", "declare -r R=1; R=2"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(1), "{output:?}");

    let output = cerf()
        .args(["-c", "declare -r R=1; unset R"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(1), "{output:?}");

    let output = cerf()
        .args(["-c", "export FOO=one; declare FOO=two; printenv FOO"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "two\n");

    let output = cerf()
        .args(["-c", "export FOO=one; FOO=two; printenv FOO"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "two\n");
}

#[test]
fn plain_assignments_keep_the_export_attribute() {
    // A plain assignment must keep the export attribute of the variable it
    // replaces, or the process environment stops updating after the first
    // reassignment and child processes see a stale value.
    let output = cerf()
        .args([
            "-c",
            "export FOO=1; FOO=2; FOO=3; printenv FOO; io.echo shell=$FOO",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "3\nshell=3\n");

    let output = cerf()
        .env("EDITOR", "nano")
        .args([
            "-c",
            "EDITOR=vim; printenv EDITOR; EDITOR=emacs; printenv EDITOR; EDITOR=nano; printenv EDITOR",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "vim\nemacs\nnano\n"
    );

    // The loop variable keeps the export attribute on every iteration, so
    // children started from the body see the current item.
    let output = cerf()
        .args(["-c", "export P=x; for P in a b { printenv P; }"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a\nb\n");

    let output = cerf()
        .args(["-c", "export FOO=1; for FOO in a b { }; printenv FOO"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "b\n");

    // An unexported variable still never reaches the environment.
    let output = cerf()
        .args(["-c", "X=1; printenv X"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");

    // io.read keeps the export attribute of the variable it fills.
    let read_input = std::env::temp_dir().join("cerf-read-export-test.txt");
    std::fs::write(&read_input, "val\n").expect("write read input");
    let script = format!(
        "export F=1; io.read F < \"{}\"; F=2; printenv F",
        read_input.display()
    );
    let output = cerf().args(["-c", &script]).output().expect("run cerf");
    let _ = std::fs::remove_file(&read_input);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "2\n");
}

#[test]
fn io_read_syncs_the_environment_only_when_variable_is_exported() {
    let read_input = std::env::temp_dir().join("cerf-read-export-attr-test.txt");
    std::fs::write(&read_input, "val\n").expect("write read input");

    // `export F` alone leaves the process environment without F, so the read
    // must sync the environment for the exported variable anyway.
    let script = format!("export F; io.read F < \"{}\"; export", read_input.display());
    let output = cerf().args(["-c", &script]).output().expect("run cerf");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("export F='val'"),
        "{output:?}"
    );

    // An unexported variable stays out of the environment even when read fills
    // it while the environment happens to lack the name.
    let script = format!(
        "ZZ_READ=1; io.read ZZ_READ < \"{}\"; printenv ZZ_READ",
        read_input.display()
    );
    let output = cerf().args(["-c", &script]).output().expect("run cerf");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    let _ = std::fs::remove_file(&read_input);
}

#[test]
fn loop_variable_with_nul_byte_stays_out_of_the_environment() {
    // A NUL byte cannot be stored in the environment; the loop must skip the
    // sync instead of panicking or failing child spawns.
    let output = cerf()
        .args([
            "-c",
            "export P=x; for P in \"$(printf 'a\\0b')\" { }; printenv P",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "x\n");
}

#[test]
fn for_loop_rejects_readonly_variables_like_other_assignments() {
    let output = cerf()
        .args([
            "-c",
            "declare -r -x R=1; for R in a b { io.echo iter; }; io.echo $R",
        ])
        .output()
        .expect("run cerf");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("readonly"),
        "{output:?}"
    );
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n");

    let output = cerf()
        .args(["-c", "declare -r R=1; for R in a { }"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn loop_environment_sync_skips_function_local_variables() {
    // Popping the function scope never restores the process environment, so
    // syncing a local loop variable would leak the last item out of the call.
    let output = cerf()
        .args([
            "-c",
            "export P=global; func f { local P; for P in a b { }; }; f; io.echo $P; printenv P; export",
        ])
        .output()
        .expect("run cerf");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("global\n"), "{output:?}");
    assert!(stdout.contains("export P='global'"), "{output:?}");
    assert!(!stdout.contains("export P='b'"), "{output:?}");
}

#[test]
fn invalid_environment_names_report_errors_instead_of_panicking() {
    for script in ["declare -x =foo", "unset a=b", "export =foo"] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), Some(1), "{script}: {output:?}");
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains("panicked"),
            "{script}: {output:?}"
        );
    }
}

#[test]
fn exit_uses_its_numeric_argument_and_last_status() {
    let output = cerf().args(["-c", "exit 5"]).output().expect("run cerf");
    assert_eq!(output.status.code(), Some(5));

    let output = cerf()
        .args(["-c", "false; exit"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(1));

    let output = cerf()
        .args(["-c", "exec; io.echo after"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "after\n");
}

#[cfg(unix)]
#[test]
fn stale_current_job_does_not_break_the_next_bare_fg() {
    let output = cerf()
        .args(["-c", "/bin/sleep 0.1 & fg; /bin/sleep 0.1 & fg"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("[1] "), "{stdout:?}");
    assert!(stdout.contains("[2] "), "{stdout:?}");
}

#[cfg(target_os = "linux")]
#[test]
fn builtins_report_write_errors_instead_of_panicking() {
    use std::fs::File;
    use std::process::Stdio;

    if !std::path::Path::new("/dev/full").exists() {
        return;
    }
    for script in [
        "io.echo hi",
        "fs.df",
        "fs.stat /etc/passwd",
        "set",
        "dirs",
        "alias q=1; alias",
        "help",
        "kill -l",
        "ulimit -a",
        "umask",
        "dir.pwd",
        "export",
    ] {
        let sink = File::create("/dev/full").expect("open /dev/full");
        let output = cerf()
            .args(["-c", script])
            .stdout(Stdio::from(sink))
            .output()
            .expect("run cerf");
        assert_eq!(output.status.code(), Some(1), "{script}: {output:?}");
        assert!(
            !String::from_utf8_lossy(&output.stderr).contains("panicked"),
            "{script}: {output:?}"
        );
    }
}

#[cfg(target_os = "linux")]
#[test]
fn history_write_error_is_reported_with_seeded_history() {
    use std::fs::File;
    use std::process::Stdio;

    if !std::path::Path::new("/dev/full").exists() {
        return;
    }
    let home = tempfile::tempdir().expect("temporary home");
    std::fs::write(home.path().join(".cerf_history"), "echo hi\n").expect("seed history");
    let sink = File::create("/dev/full").expect("open /dev/full");
    let output = cerf()
        .args(["-c", "history"])
        .env("HOME", home.path())
        .stdout(Stdio::from(sink))
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(1), "history: {output:?}");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains("panicked"),
        "history: {output:?}"
    );
}

#[cfg(target_os = "linux")]
#[test]
fn diagnostics_on_a_broken_stderr_do_not_panic() {
    use std::process::Stdio;

    let mut child = cerf()
        .args(["-c", "fs.cat /etc/passwd nosuchfile"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    drop(child.stderr.take());
    let output = child.wait_with_output().expect("wait cerf");
    assert_eq!(output.status.code(), Some(1), "{output:?}");
}

#[test]
fn internal_builtin_snapshot_does_not_delete_an_unrelated_file() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let victim = directory.path().join("victim.txt");
    std::fs::write(&victim, "keep\n").expect("write victim");

    let output = cerf()
        .env("CERF_INTERNAL_STATE", &victim)
        .args(["--internal-builtin", "io.echo", "hi"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(
        std::fs::read_to_string(&victim).expect("victim should survive"),
        "keep\n"
    );
}

#[cfg(unix)]
#[test]
fn sys_command_runs_external_commands_with_their_status() {
    let output = cerf()
        .args(["-c", "sys.command /bin/sh -c 'exit 7'"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(7), "{output:?}");
}

#[test]
fn script_mode_passes_extra_operands_as_positional_parameters() {
    let output = cerf()
        .args(["-c", "io.echo \"$1:$2:$#\"", "one", "two"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "status: {:?}", output.status);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "one:two:2\n");
}

#[test]
fn malformed_invocations_report_usage_errors() {
    let missing_script = cerf().arg("-c").output().expect("run cerf");
    assert_eq!(missing_script.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&missing_script.stderr).contains("-c requires a script"),
        "stderr: {:?}",
        String::from_utf8_lossy(&missing_script.stderr)
    );

    let extra_version = cerf()
        .args(["--version", "extra"])
        .output()
        .expect("run cerf");
    assert_eq!(extra_version.status.code(), Some(2));

    let unknown = cerf().arg("--bogus").output().expect("run cerf");
    assert_eq!(unknown.status.code(), Some(2));

    let version = cerf().arg("--version").output().expect("run cerf");
    assert!(version.status.success());
    assert!(String::from_utf8_lossy(&version.stdout).starts_with('v'));
}

#[test]
fn local_variables_stay_inside_functions() {
    let output = cerf()
        .args([
            "-c",
            "func f { local x=1; io.echo \"in:$x\" }; f; io.echo \"out:${x}\"",
        ])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "status: {:?}", output.status);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "in:1\nout:\n");
}

#[test]
fn local_outside_a_function_is_an_error() {
    let output = cerf().args(["-c", "local x=1"]).output().expect("run cerf");
    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("can only be used in a function"),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn source_and_eval_report_syntax_errors() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let bad = directory.path().join("bad.cerf");
    std::fs::write(&bad, "bad |\n").expect("write script");

    let sourced = cerf()
        .args(["-c", &format!("source '{}'", bad.display())])
        .output()
        .expect("run cerf");
    assert_eq!(sourced.status.code(), Some(2));

    let evaluated = cerf()
        .args(["-c", "eval 'if {'"])
        .output()
        .expect("run cerf");
    assert_eq!(evaluated.status.code(), Some(2));

    // Blank/comment-only input remains a successful no-op.
    let blank = cerf()
        .args(["-c", "eval '# just a comment'"])
        .output()
        .expect("run cerf");
    assert!(blank.status.success());
}

#[test]
fn alias_values_understand_double_quotes() {
    let output = cerf()
        .args(["-c", "alias q='io.echo \"a b\"'; q"])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "status: {:?}", output.status);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a b\n");
}

#[test]
fn printf_reuses_the_format_and_expands_b() {
    let output = cerf()
        .args(["-c", "printf '[%s]\\n' a b c"])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "[a]\n[b]\n[c]\n");

    let output = cerf()
        .args(["-c", "printf '%b\\n' 'a\\tb'"])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a\tb\n");

    let output = cerf()
        .args(["-c", "printf '%c %.2f %5s\\n' hello 1.5 ab"])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "h 1.50    ab\n");
}

#[test]
fn printf_writes_numeric_escapes_as_bytes() {
    let output = cerf()
        .args(["-c", r"io.printf '雪:\xc3\xa9:\377:\000%s' ok"])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"\xe9\x9b\xaa:\xc3\xa9:\xff:\0ok");
}

#[test]
fn printf_b_preserves_bytes_across_padding_reuse_and_stop() {
    let output = cerf()
        .args(["-c", r"io.printf '[%4.2b]' 'é\0377z' '\x80\cignored'"])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(output.stdout, b"[  \xc3\xa9\xff][   \x80");
}

#[test]
fn type_exits_nonzero_for_missing_names() {
    let missing = cerf()
        .args(["-c", "type cerf-definitely-missing-command"])
        .output()
        .expect("run cerf");
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("not found"),
        "stderr: {:?}",
        String::from_utf8_lossy(&missing.stderr)
    );

    let found = cerf()
        .args(["-c", "type io.echo"])
        .output()
        .expect("run cerf");
    assert!(found.status.success());

    // One missing name makes the whole invocation fail, as in POSIX.
    let mixed = cerf()
        .args(["-c", "type io.echo cerf-definitely-missing-command"])
        .output()
        .expect("run cerf");
    assert_eq!(mixed.status.code(), Some(1));
}

#[test]
fn help_exits_zero_when_help_was_printed() {
    let builtin = cerf()
        .args(["-c", "help io.echo"])
        .output()
        .expect("run cerf");
    assert!(builtin.status.success(), "status: {:?}", builtin.status);

    let missing = cerf()
        .args(["-c", "help cerf-definitely-missing-command"])
        .output()
        .expect("run cerf");
    assert_eq!(missing.status.code(), Some(127));
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("no help topics match"),
        "stderr: {:?}",
        String::from_utf8_lossy(&missing.stderr)
    );
}

#[test]
fn pushd_and_popd_refresh_pwd() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let first = directory.path().join("first");
    let second = directory.path().join("second");
    std::fs::create_dir(&first).expect("first directory");
    std::fs::create_dir(&second).expect("second directory");
    let first = std::fs::canonicalize(first).expect("canonical first");
    let second = std::fs::canonicalize(second).expect("canonical second");

    let output = cerf()
        .args([
            "-c",
            &format!(
                "cd '{}'; pushd '{}'; io.echo \"$PWD\"; popd; io.echo \"$PWD\"",
                first.display(),
                second.display()
            ),
        ])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "status: {:?}", output.status);

    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines.contains(&second.to_string_lossy().as_ref()),
        "missing new PWD in {stdout:?}"
    );
    assert_eq!(
        lines.last().copied(),
        Some(first.to_string_lossy().as_ref()),
        "popd did not restore PWD: {stdout:?}"
    );
}

#[cfg(unix)]
#[test]
fn du_reports_allocated_blocks_and_counts_hard_links_once() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let sparse = directory.path().join("sparse.bin");
    let sparse_file = std::fs::File::create(&sparse).expect("create sparse file");
    sparse_file.set_len(1024 * 1024 * 1024).expect("size file");
    drop(sparse_file);

    let output = cerf()
        .args(["-c", &format!("fs.du '{}'", sparse.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_size: u64 = stdout
        .lines()
        .next()
        .and_then(|line| line.split('\t').next())
        .and_then(|size| size.parse().ok())
        .expect("file size");
    assert!(
        first_size < 1024,
        "sparse file should use allocated blocks, got {stdout:?}"
    );

    let first = directory.path().join("a");
    let second = directory.path().join("b");
    std::fs::write(&first, vec![b'x'; 4096]).expect("write first");
    std::fs::hard_link(&first, &second).expect("hard link");

    let output = cerf()
        .args([
            "-c",
            &format!("fs.du '{}' '{}'", first.display(), second.display()),
        ])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    let file_lines = stdout
        .lines()
        .filter(|line| !line.ends_with("\ttotal"))
        .count();
    assert_eq!(file_lines, 1, "hard link counted twice: {stdout:?}");
}

#[cfg(unix)]
#[test]
fn stat_reports_symlinks_without_following_them() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let real = directory.path().join("real.txt");
    let link = directory.path().join("slink");
    let dangling = directory.path().join("dangling");
    std::fs::write(&real, b"hi").expect("write real file");
    std::os::unix::fs::symlink(&real, &link).expect("symlink");
    std::os::unix::fs::symlink("/cerf-definitely-missing", &dangling).expect("dangling symlink");

    let output = cerf()
        .args(["-c", &format!("stat '{}'", link.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("symbolic link"), "stdout: {stdout:?}");
    assert!(stdout.contains("slink ->"), "stdout: {stdout:?}");

    let output = cerf()
        .args(["-c", &format!("stat '{}'", dangling.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "dangling link should be stat-able");
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("symbolic link"),
        "stdout: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );

    let output = cerf()
        .args(["-c", &format!("stat -L '{}'", link.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("regular file"),
        "stdout: {:?}",
        String::from_utf8_lossy(&output.stdout)
    );
}

#[cfg(unix)]
#[test]
fn ls_handles_symlinks_without_following_them() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let real = directory.path().join("realdir");
    std::fs::create_dir(&real).expect("real directory");
    std::fs::write(real.join("x.txt"), b"x").expect("file in real directory");
    let link = directory.path().join("link");
    let dangling = directory.path().join("dangling");
    std::os::unix::fs::symlink(&real, &link).expect("symlink to directory");
    std::os::unix::fs::symlink("/cerf-definitely-missing", &dangling).expect("dangling symlink");

    let output = cerf()
        .args(["-c", &format!("ls '{}'", dangling.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("dangling"));

    let output = cerf()
        .args(["-c", &format!("ls -l '{}'", link.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains(" -> "), "stdout: {stdout:?}");
    assert!(!stdout.contains("x.txt"), "stdout: {stdout:?}");

    let output = cerf()
        .args(["-c", &format!("ls -F '{}'", link.display())])
        .output()
        .expect("run cerf");
    assert!(String::from_utf8_lossy(&output.stdout).contains("link@"));

    // A symlink loop must not be followed by -R.
    let top = directory.path().join("up");
    let nested = top.join("a");
    std::fs::create_dir_all(&nested).expect("nested directory");
    std::fs::write(nested.join("x.txt"), b"x").expect("nested file");
    std::os::unix::fs::symlink(&top, nested.join("up")).expect("loop symlink");
    let output = cerf()
        .args(["-c", &format!("ls -R '{}'", top.display())])
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains("up/up"),
        "recursion followed a symlink: {stdout:?}"
    );
}

#[cfg(unix)]
#[test]
fn path_search_skips_non_executable_files() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("temporary directory");
    let bad = directory.path().join("bad");
    let good = directory.path().join("good");
    std::fs::create_dir(&bad).expect("bad directory");
    std::fs::create_dir(&good).expect("good directory");
    std::fs::write(bad.join("prog"), "not executable\n").expect("bad program");
    let program = good.join("prog");
    std::fs::write(&program, "#!/bin/sh\necho GOOD\n").expect("good program");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
        .expect("make executable");

    let path = format!("{}:{}", bad.display(), good.display());
    let output = cerf()
        .args(["-c", "prog"])
        .env("PATH", path)
        .output()
        .expect("run cerf");
    assert!(output.status.success(), "status: {:?}", output.status);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "GOOD\n");
}

#[cfg(unix)]
#[test]
fn tilde_expands_for_arguments_assignments_and_globs() {
    let home = tempfile::tempdir().expect("temporary home");
    // macOS reports temporary directories under /var, which resolves through
    // the /private/var symlink. Use the canonical path for HOME so the
    // expected output is identical on every platform.
    let home_dir = home.path().canonicalize().expect("canonical home");
    std::fs::write(home_dir.join("visible.txt"), b"x").expect("visible file");
    let visible = home_dir.join("visible.txt");

    let output = cerf()
        .args(["-c", "/bin/echo ~"])
        .env("HOME", &home_dir)
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        home_dir.to_string_lossy()
    );

    // Globbing happens after tilde expansion.
    let output = cerf()
        .args(["-c", "io.echo ~/visible*"])
        .env("HOME", &home_dir)
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        visible.to_string_lossy()
    );

    // Assignments expand a leading tilde too.
    let output = cerf()
        .args(["-c", "X=~/visible.txt; io.echo \"$X\""])
        .env("HOME", &home_dir)
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).trim_end(),
        visible.to_string_lossy()
    );

    // Quoted tildes stay literal.
    let output = cerf()
        .args(["-c", "io.echo \"~\" '~'"])
        .env("HOME", &home_dir)
        .output()
        .expect("run cerf");
    assert!(output.status.success());
    assert_eq!(String::from_utf8_lossy(&output.stdout), "~ ~\n");
}

#[test]
fn huge_timeouts_are_rejected_without_panicking() {
    let huge = "18446744073709551615";
    for command in [
        format!("net.wfp 127.0.0.1 80 --timeout {huge}"),
        format!("net.socket 127.0.0.1 80 --connect-timeout {huge}"),
        format!("net.socket --udp 127.0.0.1 80 --idle-timeout {huge}"),
        format!("net.req http://127.0.0.1/ --timeout {huge}"),
        format!("net.req http://127.0.0.1/ --connect-timeout {huge}"),
    ] {
        let output = cerf().args(["-c", &command]).output().expect("run cerf");
        assert_eq!(
            output.status.code(),
            Some(1),
            "{command} exited with {:?}",
            output.status
        );
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("too large"),
            "{command} stderr: {:?}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn string_search_and_match_filter_stdin() {
    let matched = cerf()
        .args(["-c", "io.printf 'alpha\\nbeta\\ngamma\\n' | str.search et"])
        .output()
        .expect("run cerf");
    assert_eq!(matched.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&matched.stdout), "beta\n");

    let missing = cerf()
        .args(["-c", "io.printf 'alpha\\nbeta\\n' | str.search zzz"])
        .output()
        .expect("run cerf");
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());

    let regex = cerf()
        .args(["-c", "io.printf 'alpha\\nbeta\\ngamma\\n' | str.match '^g'"])
        .output()
        .expect("run cerf");
    assert_eq!(regex.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&regex.stdout), "gamma\n");
}

#[test]
fn string_search_matches_literally() {
    let output = cerf()
        .args(["-c", "str.search '.*' 'a.*b' 'axb'"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a.*b\n");
}

#[test]
fn string_match_rejects_an_invalid_regex() {
    let output = cerf()
        .args(["-c", "str.match '(' x"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("invalid pattern"),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn string_count_and_replace_work_on_stdin() {
    let counted = cerf()
        .args(["-c", "io.printf 'a1b22c333' | str.count -r '[0-9]+'"])
        .output()
        .expect("run cerf");
    assert_eq!(counted.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&counted.stdout), "3\n");

    let replaced = cerf()
        .args(["-c", "io.printf 'a1b22c333' | str.replace -r '[0-9]+' '#'"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&replaced.stdout), "a#b#c#\n");
}

#[test]
fn string_replace_keeps_literal_dollars_and_expands_regex_groups() {
    let literal = cerf()
        .args(["-c", "str.replace x '$1' x"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&literal.stdout), "$1\n");

    let regex = cerf()
        .args(["-c", "str.replace -r '(\\w+)@(\\w+)' '$2:$1' user@host"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&regex.stdout), "host:user\n");

    let first = cerf()
        .args(["-c", "str.replace --first an X banana"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&first.stdout), "bXana\n");
}

#[test]
fn string_count_rejects_an_invalid_regex() {
    let output = cerf()
        .args(["-c", "str.count -r '[' x"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn string_split_and_join_round_trip_a_pipeline() {
    let output = cerf()
        .args(["-c", "str.split , a,b,c | str.join -"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a-b-c\n");

    let characters = cerf()
        .args(["-c", "str.split '' abc"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&characters.stdout), "a\nb\nc\n");

    let limited = cerf()
        .args(["-c", "str.split -n 2 , a,b,c"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&limited.stdout), "a\nb,c\n");

    let regex = cerf()
        .args(["-c", "str.split -r '[0-9]+' 'a1b22c'"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&regex.stdout), "a\nb\nc\n");

    let stdin = cerf()
        .args(["-c", "io.printf 'a\\nb\\n' | str.join ,"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&stdin.stdout), "a,b\n");
}

#[test]
fn string_slice_uses_character_indexes() {
    let output = cerf()
        .args(["-c", "str.slice -n 3 1 abcdef"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "bcd\n");

    let negative = cerf()
        .args(["-c", "str.slice -2 abcdef"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&negative.stdout), "ef\n");

    let empty = cerf()
        .args(["-c", "str.slice -n 0 1 abc"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&empty.stdout), "\n");
}

#[test]
fn string_trim_strips_whitespace_and_characters() {
    let output = cerf()
        .args(["-c", "io.printf '  hello  \\n' | str.trim"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "hello\n");

    let left = cerf()
        .args(["-c", "str.trim --left --chars x 'xxhixx'"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&left.stdout), "hixx\n");
}

#[test]
fn string_case_converts_between_styles() {
    for (style, input, expected) in [
        ("snake", "HelloWorld", "hello_world\n"),
        ("kebab", "HTTPServer", "http-server\n"),
        ("camel", "hello-world", "helloWorld\n"),
        ("pascal", "hello_world", "HelloWorld\n"),
        ("upper", "mixed", "MIXED\n"),
        ("title", "hELLO wORLD", "Hello World\n"),
    ] {
        let output = cerf()
            .args(["-c", &format!("str.case {style} '{input}'")])
            .output()
            .expect("run cerf");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "style {style}"
        );
    }
}

#[test]
fn string_case_rejects_unknown_styles() {
    let output = cerf()
        .args(["-c", "str.case shout x"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(2));
}

#[test]
fn string_escape_round_trips_through_pipelines() {
    let shell = cerf()
        .args(["-c", "str.escape shell \"it's\" | str.unescape shell"])
        .output()
        .expect("run cerf");
    assert_eq!(shell.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&shell.stdout), "it's\n");

    let url = cerf()
        .args(["-c", "str.escape url 'a b/c'"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&url.stdout), "a%20b%2Fc\n");

    let json = cerf()
        .args(["-c", "str.escape json 'a\"b'"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&json.stdout), "a\\\"b\n");
}

#[test]
fn string_unescape_rejects_invalid_escapes() {
    let output = cerf()
        .args(["-c", "str.unescape url '%ZZ'"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("invalid percent escape"),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn string_commands_are_registered() {
    for name in [
        "str.search",
        "str.match",
        "str.replace",
        "str.slice",
        "str.split",
        "str.join",
        "str.trim",
        "str.case",
        "str.escape",
        "str.unescape",
        "str.len",
        "str.starts",
        "str.ends",
        "str.contains",
        "str.count",
    ] {
        let output = cerf()
            .args(["-c", &format!("sys.type {name}")])
            .output()
            .expect("run cerf");
        assert_eq!(output.status.code(), Some(0), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("is a shell builtin"),
            "{name}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn string_len_counts_characters() {
    let output = cerf()
        .args(["-c", "str.len 'héllo'"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "5\n");

    let stdin = cerf()
        .args(["-c", "io.printf 'ab\\né\\n' | str.len"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&stdin.stdout), "2\n1\n");
}

#[test]
fn string_predicates_report_match_status() {
    for (script, expected) in [
        ("str.starts pre prelude", 0),
        ("str.starts pre lude", 1),
        ("str.starts -i PRE prelude", 0),
        ("str.ends ing testing", 0),
        ("str.ends ing tested", 1),
        ("str.contains ell hello", 0),
        ("str.contains zzz hello", 1),
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), Some(expected), "{script}");
        assert!(output.stdout.is_empty(), "{script} printed output");
    }

    let stdin = cerf()
        .args(["-c", "io.printf 'alpha\\nbeta\\n' | str.contains et"])
        .output()
        .expect("run cerf");
    assert_eq!(stdin.status.code(), Some(0));
}

#[test]
fn string_predicates_stop_at_an_early_match() {
    use std::io::Write;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let mut child = cerf()
        .args(["-c", "str.contains needle"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn cerf");
    let mut stdin = child.stdin.take().expect("stdin");
    stdin.write_all(b"needle\n").expect("write stdin");
    stdin.flush().expect("flush stdin");

    // Keep stdin open: the predicate must exit on the match, not wait for EOF.
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        if let Some(status) = child.try_wait().expect("wait for cerf") {
            assert_eq!(status.code(), Some(0));
            return;
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            panic!("str.contains waited for EOF after an early match");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn string_stdin_does_not_leak_a_redirect_into_later_reads() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("input.txt");
    std::fs::write(&path, "needle\nsecond\nthird\n").expect("write input");

    // The predicate stops at the first line; its remaining read-ahead must not
    // be handed to a later command after stdin is restored.
    let output = cerf()
        .args([
            "-c",
            "str.contains needle < input.txt; io.read x; io.echo \"x=[$x]\"",
        ])
        .current_dir(directory.path())
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "x=[]\n");

    // A redirect that covers both commands keeps its unread lines: `io.read`
    // only succeeds while the second line is still reachable. The status is
    // asserted rather than the value because Windows runs a redirected block
    // in a subshell that re-quotes its script, so `$x` would stay literal.
    let output = cerf()
        .args([
            "-c",
            "if true { str.contains needle; io.read x } < input.txt",
        ])
        .current_dir(directory.path())
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0));

    // `io.read` must not leave buffered bytes that `str.join` would print as
    // if they came from its own standard input.
    let output = cerf()
        .args(["-c", &format!("io.read x < {}; str.join ,", path.display())])
        .stdin(std::process::Stdio::null())
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "\n");
}

#[test]
fn string_predicate_leaves_unread_pipe_records_for_later_commands() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = cerf()
        .args(["-c", "str.contains needle; io.read x; io.echo \"x=[$x]\""])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"needle\nsecond\n")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "x=[second]\n");
}

#[cfg(unix)]
#[test]
fn external_reader_gets_unread_pipe_bytes_after_temporary_redirect() {
    use std::{io::Write, process::Stdio};

    let directory = tempfile::tempdir().expect("temporary directory");
    std::fs::write(
        directory.path().join("redirect.txt"),
        b"redirected\nignored\n",
    )
    .expect("write redirect");
    let mut child = cerf()
        .args([
            "-c",
            "str.contains needle && str.contains redirected < redirect.txt && /bin/cat",
        ])
        .current_dir(directory.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"needle\noriginal\n\x00\xff")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert!(output.status.success(), "{output:?}");
    assert_eq!(output.stdout, b"original\n\x00\xff");
}

#[cfg(unix)]
#[test]
fn string_write_failure_leaves_unread_pipe_records_for_later_commands() {
    use std::io::Write;
    use std::process::Stdio;

    let directory = tempfile::tempdir().expect("temporary directory");
    let result_path = directory.path().join("result.txt");
    let script = format!(
        "str.join ,; io.read x; io.echo \"x=[$x]\" > '{}'",
        result_path.display()
    );
    let mut child = cerf()
        .args(["-c", &script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    // Closing the read end makes the command's own stdout writes fail without
    // depending on a platform-specific full device. Later output goes to a
    // file so it can still be checked.
    drop(child.stdout.take());
    // A record large enough to make the buffered writer report the failed
    // write before the rest of the input has been visited.
    let first = "x".repeat(20_000);
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(format!("{first}\nsecond\nthird\n").as_bytes())
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("write error"),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(&result_path).expect("read result"),
        "x=[second]\n"
    );
}

#[cfg(unix)]
#[test]
fn string_predicate_read_error_is_not_a_no_match() {
    let output = cerf()
        .args(["-c", "str.contains needle < /"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("read error"),
        "stderr: {:?}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn string_stdin_keeps_a_trailing_carriage_return() {
    use std::io::Write;
    use std::process::Stdio;

    let mut child = cerf()
        .args(["-c", "str.len"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    child
        .stdin
        .take()
        .expect("stdin")
        .write_all(b"a\r\nb\r")
        .expect("write stdin");
    let output = child.wait_with_output().expect("wait cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "1\n2\n");
}

#[test]
fn string_options_may_follow_operands() {
    for (script, expected) in [
        ("str.search HELLO -i hello", "hello\n"),
        ("str.split , -n 2 a,b,c", "a\nb,c\n"),
        ("str.slice 1 -n 2 abcdef", "bc\n"),
        ("str.trim '  x  ' --right", "  x\n"),
        ("str.replace an X banana --first", "bXana\n"),
        ("str.count a -i banana", "3\n"),
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{script}"
        );
        assert_eq!(output.status.code(), Some(0), "{script}");
    }
}

#[test]
fn format_commands_are_registered() {
    for name in [
        "fmt.pad",
        "fmt.truncate",
        "fmt.wrap",
        "fmt.indent",
        "fmt.num",
        "fmt.bytes",
        "fmt.duration",
        "fmt.table",
    ] {
        let output = cerf()
            .args(["-c", &format!("sys.type {name}")])
            .output()
            .expect("run cerf");
        assert_eq!(output.status.code(), Some(0), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("is a shell builtin"),
            "{name}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn format_text_commands_use_display_width() {
    let output = cerf()
        .args([
            "-c",
            "fmt.pad -w 6 日本; fmt.pad -w 7 --align center abc; fmt.truncate -w 5 -e '…' 'hello world'; fmt.truncate -w 5 -e '…' 日本語",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "日本  \n  abc  \nhell…\n日本…\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_wrap_and_indent_process_stdin() {
    let output = cerf()
        .args([
            "-c",
            "io.printf 'the quick brown fox\\n' | fmt.wrap -w 10\nio.printf 'a\\nb\\n' | fmt.indent -n 2\nio.printf '    a\\n  b\\n' | fmt.indent -n 2 --unindent",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "the quick\nbrown fox\n  a\n  b\n  a\nb\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_wrap_defaults_to_columns() {
    let output = cerf()
        .env("COLUMNS", "10")
        .args(["-c", "fmt.wrap 'the quick brown fox'"])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "the quick\nbrown fox\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_num_formats_decimals_and_grouping() {
    let output = cerf()
        .args([
            "-c",
            "fmt.num 1234567.891; fmt.num -d 2 1.005; fmt.num -d 2 -1.005; fmt.num --no-group 1234.5; fmt.num --thousands . --decimal , 1234.5; fmt.num --sign 42",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "1,234,567.891\n1.01\n-1.01\n1234.5\n1.234,5\n+42\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_bytes_scales_units() {
    let output = cerf()
        .args([
            "-c",
            "fmt.bytes 1536; fmt.bytes --si 1500; fmt.bytes --iec 1536; fmt.bytes --space 1024; fmt.bytes -d 0 1536; fmt.bytes -1",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "1.5K\n1.5kB\n1.5KiB\n1 K\n2K\n-1B\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_duration_formats_units() {
    let output = cerf()
        .args([
            "-c",
            "fmt.duration 3725; fmt.duration -m 1500; fmt.duration 0.5; fmt.duration --clock 3725; fmt.duration --clock -m 1500; fmt.duration --long 3725; fmt.duration -1",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "1h 2m 5s\n1s 500ms\n500ms\n01:02:05\n00:00:01.500\n1 hour 2 minutes 5 seconds\n-1s\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_table_aligns_tab_separated_columns() {
    let output = cerf()
        .args([
            "-c",
            "io.printf 'NAME\\tAGE\\nAlice\\t9\\nBob\\t10\\n' | fmt.table\nio.printf 'NAME\\tAGE\\nAlice\\t9\\nBob\\t10\\n' | fmt.table --sep \"\\t\"\nio.printf '日本\\tx\\nab\\tlong\\n' | fmt.table",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "NAME   AGE\nAlice  9\nBob    10\nNAME   AGE\nAlice  9\nBob    10\n日本  x\nab    long\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_table_supports_separators_alignment_and_headers() {
    let output = cerf()
        .args([
            "-c",
            "io.printf 'name,size\\na,2\\nbbb,10\\n' | fmt.table --sep , --header --align l,auto",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "name  size\n────  ────\na        2\nbbb     10\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_table_supports_whitespace_gaps_and_trimming() {
    let output = cerf()
        .args([
            "-c",
            "io.printf '  a   bb \\n ccc  d  \\n' | fmt.table --ws --gap 1\nio.printf ' a , b \\nc , dd\\n' | fmt.table --sep , --trim --align l,r",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "a   bb\nccc d\na   b\nc  dd\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_table_draws_unicode_and_ascii_borders() {
    let output = cerf()
        .args([
            "-c",
            "io.printf 'a\\tbb\\nccc\\td\\n' | fmt.table --border --header\nio.printf 'a\\tbb\\nccc\\td\\n' | fmt.table --border --ascii",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "┌─────┬────┐\n│ a   │ bb │\n├─────┼────┤\n│ ccc │ d  │\n└─────┴────┘\n+-----+----+\n| a   | bb |\n| ccc | d  |\n+-----+----+\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_table_header_rule_without_borders() {
    let output = cerf()
        .args([
            "-c",
            "io.printf 'NAME\\tAGE\\nAlice\\t9\\nBob\\t10\\n' | fmt.table --header --ascii",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "NAME   AGE\n-----  ---\nAlice  9\nBob    10\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_table_reads_redirected_stdin() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("table.tsv");
    std::fs::write(&input, "a\tbb\nccc\td\n").expect("write input");

    let script = format!("fmt.table < '{}'", input.display());
    let output = cerf().args(["-c", &script]).output().expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "a    bb\nccc  d\n");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_commands_honor_redirects_and_pipelines() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("input.txt");
    let output_path = directory.path().join("output.txt");
    std::fs::write(&input, "hello\n").expect("write input");

    let script = format!(
        "fmt.pad -w 8 < '{}' > '{}'",
        input.display(),
        output_path.display()
    );
    let output = cerf().args(["-c", &script]).output().expect("run cerf");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(&output_path).expect("read output"),
        "hello   \n"
    );

    let piped = cerf()
        .args(["-c", "io.printf 'a b c\\n' | fmt.wrap -w 3"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&piped.stdout), "a b\nc\n");
    assert_eq!(piped.status.code(), Some(0));
}

#[test]
fn format_signed_operands_are_not_options() {
    let output = cerf()
        .args(["-c", "fmt.num -1; fmt.bytes -1; fmt.duration -1"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "-1\n-1B\n-1s\n");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn format_options_may_follow_operands() {
    for (script, expected) in [
        ("fmt.pad x -w 4", "x   \n"),
        ("fmt.truncate abcdef -w 3", "abc\n"),
        ("fmt.num 1234 --no-group", "1234\n"),
        ("fmt.bytes 1536 -d 0", "2K\n"),
        ("fmt.duration 3725 --clock", "01:02:05\n"),
        (
            "fmt.table 'a,b' 'ccc,dd' --sep , --align l,r",
            "a     b\nccc  dd\n",
        ),
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{script}"
        );
        assert_eq!(output.status.code(), Some(0), "{script}");
    }
}

#[test]
fn format_commands_report_usage_errors() {
    for script in [
        "fmt.pad abc",
        "fmt.pad -w 3 --align up x",
        "fmt.truncate -w 3 --bogus x",
        "fmt.wrap -w 0 x",
        "fmt.indent -n -1 x",
        "fmt.num 1e6",
        "fmt.bytes 1.5",
        "fmt.duration 1.2.3",
        "fmt.bytes --si --iec 1",
        "fmt.duration --clock --long 1",
        "fmt.table --sep ''",
        "fmt.table --sep '\\q'",
        "fmt.table --sep '\\xGG'",
        "fmt.table --sep , --ws",
        "fmt.table --border --gap 1",
        "fmt.table --align up",
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), Some(2), "{script}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("cerf: fmt."), "{script}: {stderr}");
    }
}

#[test]
fn time_commands_are_registered() {
    for name in ["time.now", "time.sleep", "time.elapsed"] {
        let output = cerf()
            .args(["-c", &format!("sys.type {name}")])
            .output()
            .expect("run cerf");
        assert_eq!(output.status.code(), Some(0), "{name}");
        assert!(
            String::from_utf8_lossy(&output.stdout).contains("is a shell builtin"),
            "{name}: {}",
            String::from_utf8_lossy(&output.stdout)
        );
    }
}

#[test]
fn time_now_reports_iso_local_and_utc_times() {
    for script in ["time.now", "time.now --iso", "time.now --utc --iso"] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), Some(0), "{script}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout.trim();
        assert!(
            chrono::DateTime::parse_from_rfc3339(line).is_ok(),
            "{script}: {stdout:?}"
        );
        if script.contains("--utc") {
            assert!(line.ends_with('Z'), "{script}: {stdout:?}");
        }
    }
}

#[test]
fn time_now_reports_timestamp_custom_format_and_redirects() {
    let before = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after epoch")
        .as_secs() as i64;
    let output = cerf()
        .args(["-c", "time.now --timestamp"])
        .output()
        .expect("run cerf");
    let after = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after epoch")
        .as_secs() as i64;
    assert_eq!(output.status.code(), Some(0));
    let reported: i64 = String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse()
        .expect("timestamp is an integer");
    assert!(
        reported >= before - 1 && reported <= after + 1,
        "reported {reported}, expected between {before} and {after}"
    );

    let custom = cerf()
        .args(["-c", "time.now --utc --format fixed"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&custom.stdout), "fixed\n");
    assert_eq!(custom.status.code(), Some(0));

    let directory = tempfile::tempdir().expect("temporary directory");
    let output_path = directory.path().join("now.txt");
    let script = format!("time.now --utc > '{}'", output_path.display());
    let redirected = cerf().args(["-c", &script]).output().expect("run cerf");
    assert_eq!(redirected.status.code(), Some(0));
    assert!(redirected.stdout.is_empty());
    let saved = std::fs::read_to_string(&output_path).expect("read redirected output");
    assert!(saved.trim().ends_with('Z'), "{saved:?}");
}

#[test]
fn time_now_reports_usage_errors() {
    for script in [
        "time.now --iso --timestamp",
        "time.now --bogus",
        "time.now extra",
        "time.now --format",
        "time.now --format '%Q'",
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), Some(2), "{script}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("cerf: time.now"), "{script}: {stderr}");
    }
}

#[test]
fn time_sleep_waits_and_sums_units() {
    let started = std::time::Instant::now();
    let output = cerf()
        .args(["-c", "time.sleep 40ms 40ms"])
        .output()
        .expect("run cerf");
    let elapsed = started.elapsed();
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    assert!(output.stderr.is_empty());
    assert!(
        elapsed >= std::time::Duration::from_millis(70),
        "slept only {elapsed:?}"
    );
}

#[test]
fn time_sleep_reports_usage_errors_without_sleeping() {
    for script in [
        "time.sleep",
        "time.sleep nope",
        "time.sleep -1s",
        "time.sleep 1h",
        "time.sleep 1.2.3s",
        "time.sleep 80000m",
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), Some(2), "{script}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("cerf: time.sleep"), "{script}: {stderr}");
    }
}

fn parse_elapsed_seconds(stderr: &str) -> f64 {
    let line = stderr.lines().next().unwrap_or("");
    let value = line
        .strip_prefix("elapsed: ")
        .and_then(|rest| rest.strip_suffix('s'))
        .unwrap_or_else(|| panic!("unexpected elapsed output: {stderr:?}"));
    value
        .parse()
        .unwrap_or_else(|_| panic!("invalid elapsed duration: {stderr:?}"))
}

#[test]
fn time_elapsed_runs_code_and_prints_timing_to_stderr() {
    let output = cerf()
        .args(["-c", "time.elapsed 'io.echo start; io.echo end'"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "start\nend\n");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(stderr.lines().count(), 1, "{stderr:?}");
    assert!(parse_elapsed_seconds(&stderr) >= 0.0, "{stderr:?}");

    let output = cerf()
        .args(["-c", "time.elapsed 'time.sleep 40ms'"])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        parse_elapsed_seconds(&stderr) >= 0.035,
        "elapsed time did not cover the sleep: {stderr:?}"
    );
}

#[test]
fn time_elapsed_preserves_state_and_exit_status() {
    let persisted = cerf()
        .args(["-c", "time.elapsed 'answer=42'; io.echo $answer"])
        .output()
        .expect("run cerf");
    assert_eq!(persisted.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&persisted.stdout), "42\n");
    assert!(
        parse_elapsed_seconds(&String::from_utf8_lossy(&persisted.stderr)) >= 0.0,
        "{:?}",
        String::from_utf8_lossy(&persisted.stderr)
    );

    let failed = cerf()
        .args(["-c", "time.elapsed 'test.false'"])
        .output()
        .expect("run cerf");
    assert_eq!(failed.status.code(), Some(1));
    assert!(failed.stdout.is_empty());
    assert!(
        parse_elapsed_seconds(&String::from_utf8_lossy(&failed.stderr)) >= 0.0,
        "{:?}",
        String::from_utf8_lossy(&failed.stderr)
    );
}

#[test]
fn time_elapsed_handles_missing_invalid_and_blank_code() {
    let missing = cerf()
        .args(["-c", "time.elapsed"])
        .output()
        .expect("run cerf");
    assert_eq!(missing.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&missing.stderr).contains("cerf: time.elapsed: missing CODE"),
        "{:?}",
        String::from_utf8_lossy(&missing.stderr)
    );

    let invalid = cerf()
        .args(["-c", "time.elapsed 'if'"])
        .output()
        .expect("run cerf");
    assert_eq!(invalid.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&invalid.stderr);
    assert!(stderr.contains("syntax error"), "{stderr:?}");
    assert!(!stderr.contains("elapsed:"), "{stderr:?}");

    let blank = cerf()
        .args(["-c", "time.elapsed '# just a comment'"])
        .output()
        .expect("run cerf");
    assert_eq!(blank.status.code(), Some(0));
    assert!(blank.stdout.is_empty());
    assert!(
        parse_elapsed_seconds(&String::from_utf8_lossy(&blank.stderr)) >= 0.0,
        "{:?}",
        String::from_utf8_lossy(&blank.stderr)
    );
}

#[test]
fn command_substitution_captures_output_and_trims_trailing_newlines() {
    for (script, expected) in [
        ("io.echo \"$(io.echo hello)\"", "hello\n"),
        ("io.echo \"[$(printf 'a\\n\\n')]\"", "[a]\n"),
        ("io.echo \"outer$(io.echo inner)end\"", "outerinnerend\n"),
        ("io.echo \"$(io.echo \"$(io.echo deep)\")\"", "deep\n"),
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{script}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(output.status.code(), Some(0), "{script}");
    }
}

#[test]
fn command_substitution_inherits_unexported_shell_state() {
    let output = cerf()
        .args([
            "-c",
            "X=unexported; func greet { io.echo \"hi $1\" }; alias say=io.echo; \
             io.echo \"[$(greet $X)]\"; io.echo \"$(say alias)\"; \
             set -- one two; io.echo \"$(io.echo \"$1-$2\")\"",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "[hi unexported]\nalias\none-two\n",
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn command_substitution_output_is_data_not_syntax() {
    for (script, expected) in [
        ("io.echo \"$(io.echo '$HOME')\"", "$HOME\n"),
        (
            "io.echo \"$(io.echo '$(io.echo should-not-run)')\"",
            "$(io.echo should-not-run)\n",
        ),
        ("io.echo '$(io.echo literal)'", "$(io.echo literal)\n"),
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            expected,
            "{script}"
        );
        assert_eq!(output.status.code(), Some(0), "{script}");
    }
}

#[test]
fn command_substitution_stays_one_word_and_globs_only_when_unquoted() {
    let directory = tempfile::tempdir().expect("temporary directory");
    std::fs::write(directory.path().join("a.rs"), "").expect("write a.rs");
    std::fs::write(directory.path().join("b.rs"), "").expect("write b.rs");

    let script = "for x in $(io.echo \"a b\") { io.echo \"[$x]\" }; \
                  io.echo $(io.echo '*.rs'); io.echo \"$(io.echo '*.rs')\"";
    let output = cerf()
        .args(["-c", script])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "[a b]\na.rs b.rs\n*.rs\n",
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn command_substitution_works_in_names_assignments_and_redirects() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let output = cerf()
        .args([
            "-c",
            "$(io.echo io.echo) name; X=$(io.echo value); io.echo \"[$X]\"; \
             io.echo redirect > $(io.echo out.txt); fs.cat out.txt",
        ])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "name\n[value]\nredirect\n",
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn assignment_only_status_comes_from_the_last_substitution() {
    let failed = cerf()
        .args(["-c", "X=$(test.false)"])
        .output()
        .expect("run cerf");
    assert_eq!(failed.status.code(), Some(1));

    let succeeded = cerf()
        .args(["-c", "X=$(test.true)"])
        .output()
        .expect("run cerf");
    assert_eq!(succeeded.status.code(), Some(0));

    let outer = cerf()
        .args(["-c", "io.echo $(test.false)"])
        .output()
        .expect("run cerf");
    assert_eq!(outer.status.code(), Some(0));
}

#[test]
fn command_substitution_rejects_arithmetic_backticks_and_unclosed_groups() {
    for script in [
        "io.echo $((1 + 2))",
        "io.echo `date`",
        "io.echo $(io.echo hi",
    ] {
        let output = cerf().args(["-c", script]).output().expect("run cerf");
        assert_eq!(output.status.code(), Some(2), "{script}: {output:?}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains("syntax error"),
            "{script}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn substitution_diagnostics_precede_in_process_redirects() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("err.txt");
    let script = format!(
        "io.echo \"$(io.echo inner-err >&2)\" 2> '{}'",
        path.display()
    );
    let output = cerf()
        .args(["-c", &script])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");

    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "\n");
    assert_eq!(String::from_utf8_lossy(&output.stderr), "inner-err\n");
    assert_eq!(std::fs::read_to_string(&path).expect("redirect file"), "");
}

#[test]
fn subshell_isolates_shell_state_from_the_parent() {
    let output = cerf()
        .args([
            "-c",
            "X=parent; func f { io.echo function }; alias say=io.echo; \
             (X=child; func g { io.echo local }; alias say=io.echo-local; \
              io.echo $X; f); io.echo $X; f",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "child\nfunction\nparent\nfunction\n",
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn subshell_inherits_unexported_state_and_does_not_leak_changes() {
    let output = cerf()
        .args([
            "-c",
            "X=unexported; func f { io.echo \"fn:$1\" }; (io.echo \"$X\"; f arg); \
             (func only { io.echo only }; only); only",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "unexported\nfn:arg\nonly\n",
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(127));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("command not found: only"),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
fn subshell_isolates_the_working_directory() {
    let directory = tempfile::tempdir().expect("temporary directory");
    std::fs::create_dir(directory.path().join("sub")).expect("create subdirectory");
    let output = cerf()
        .args(["-c", "(dir.cd sub; dir.pwd); dir.pwd"])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0));
    let stdout = String::from_utf8_lossy(&output.stdout);
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.len(), 2, "{stdout:?}");
    assert!(lines[0].ends_with("sub"), "{stdout:?}");
    assert_ne!(lines[0], lines[1], "{stdout:?}");
}

#[test]
fn subshell_status_exit_and_continuation_follow_a_child() {
    let failed = cerf()
        .args(["-c", "(test.false)"])
        .output()
        .expect("run cerf");
    assert_eq!(failed.status.code(), Some(1));

    let exited = cerf()
        .args(["-c", "(sys.exit 7)"])
        .output()
        .expect("run cerf");
    assert_eq!(exited.status.code(), Some(7));

    let continued = cerf()
        .args(["-c", "(sys.exit 7); io.echo after"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&continued.stdout), "after\n");
    assert_eq!(continued.status.code(), Some(0));
}

#[test]
fn subshells_work_in_redirects_pipelines_and_nesting() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let path = directory.path().join("out.txt");
    let script = format!(
        "(io.echo redirected) > '{}'; fs.cat '{}'; \
         (io.echo piped) | str.trim; ((io.echo nested)); \
         (io.echo \"$(io.echo substituted)\")",
        path.display(),
        path.display()
    );
    let output = cerf()
        .args(["-c", &script])
        .current_dir(directory.path())
        .output()
        .expect("run cerf");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "redirected\npiped\nnested\nsubstituted\n",
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn background_subshell_is_registered_and_isolated() {
    let output = cerf()
        .args(["-c", "X=parent; (X=child; io.echo $X) & wait; io.echo $X"])
        .output()
        .expect("run cerf");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("[1] "), "{stdout:?}");
    assert!(stdout.contains("child"), "{stdout:?}");
    assert!(stdout.lines().any(|line| line == "parent"), "{stdout:?}");
    assert_eq!(output.status.code(), Some(0));
}

#[test]
fn subshells_are_recognized_after_negation_and_pipes() {
    let negated = cerf()
        .args(["-c", "! (test.false)"])
        .output()
        .expect("run cerf");
    assert_eq!(negated.status.code(), Some(0), "{negated:?}");

    let inverted = cerf()
        .args(["-c", "! (test.true)"])
        .output()
        .expect("run cerf");
    assert_eq!(inverted.status.code(), Some(1), "{inverted:?}");

    let piped = cerf()
        .args(["-c", "io.echo hi | (str.trim)"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&piped.stdout), "hi\n");
    assert_eq!(piped.status.code(), Some(0), "{piped:?}");
}

#[test]
fn a_command_may_follow_a_block_closed_by_brace_on_its_own_line() {
    let func = cerf()
        .args(["-c", "func hello {\n    echo \"Hello, Cerf!\"\n}\nhello\n"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&func.stdout), "Hello, Cerf!\n");
    assert_eq!(func.status.code(), Some(0), "{func:?}");

    let if_case = cerf()
        .args(["-c", "if test.true {\n echo in\n}\necho after\n"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&if_case.stdout), "in\nafter\n");
    assert_eq!(if_case.status.code(), Some(0), "{if_case:?}");

    let for_case = cerf()
        .args(["-c", "for x in a b {\n echo $x\n}\necho after\n"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&for_case.stdout), "a\nb\nafter\n");
    assert_eq!(for_case.status.code(), Some(0), "{for_case:?}");

    let while_case = cerf()
        .args(["-c", "while test.false {\n echo x\n}\necho after\n"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&while_case.stdout), "after\n");
    assert_eq!(while_case.status.code(), Some(0), "{while_case:?}");

    let loop_case = cerf()
        .args(["-c", "loop {\n break\n}\necho after\n"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&loop_case.stdout), "after\n");
    assert_eq!(loop_case.status.code(), Some(0), "{loop_case:?}");

    let else_next_line = cerf()
        .args([
            "-c",
            "if test.false {\n echo a\n}\nelse {\n echo b\n}\necho done\n",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&else_next_line.stdout), "b\ndone\n");
    assert_eq!(else_next_line.status.code(), Some(0), "{else_next_line:?}");

    // The explicit connector on the same line keeps working.
    let semicolon = cerf()
        .args(["-c", "func hello {\n echo hi\n}; hello\n"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&semicolon.stdout), "hi\n");
    assert_eq!(semicolon.status.code(), Some(0), "{semicolon:?}");

    // Gluing a token to the closing brace without a connector stays an error.
    let glued = cerf()
        .args(["-c", "if test.true { echo hi } echo after"])
        .output()
        .expect("run cerf");
    assert_eq!(glued.status.code(), Some(2), "{glued:?}");
}

#[test]
fn a_hash_after_a_closing_brace_or_paren_continues_the_word() {
    let expansion = cerf()
        .args(["-c", "X=abc; io.echo ${X}#x"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&expansion.stdout), "abc#x\n");
    assert_eq!(expansion.status.code(), Some(0), "{expansion:?}");

    let substitution = cerf()
        .args(["-c", "io.echo $(echo hi)#x"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&substitution.stdout), "hi#x\n");
    assert_eq!(substitution.status.code(), Some(0), "{substitution:?}");

    let literal_paren = cerf()
        .args(["-c", "io.echo (a)#x"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&literal_paren.stdout), "(a)#x\n");
    assert_eq!(literal_paren.status.code(), Some(0), "{literal_paren:?}");

    let glued_brace = cerf()
        .args(["-c", "io.echo a}#b"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&glued_brace.stdout), "a}#b\n");
    assert_eq!(glued_brace.status.code(), Some(0), "{glued_brace:?}");

    // A syntax close still starts a comment, like bash.
    let subshell = cerf()
        .args(["-c", "(echo hi)#x"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&subshell.stdout), "hi\n");
    assert_eq!(subshell.status.code(), Some(0), "{subshell:?}");
}

#[test]
fn standalone_assignments_reject_invalid_identifiers() {
    let positional = cerf()
        .args(["-c", "1=oops; io.echo \"[$1]\""])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&positional.stdout), "[]\n");
    assert!(
        String::from_utf8_lossy(&positional.stderr).contains("not a valid identifier"),
        "{positional:?}"
    );

    let dashed = cerf()
        .args(["-c", "x-y=3; set"])
        .output()
        .expect("run cerf");
    assert!(
        String::from_utf8_lossy(&dashed.stderr).contains("not a valid identifier"),
        "{dashed:?}"
    );
    assert!(!String::from_utf8_lossy(&dashed.stdout).contains("x-y=3"));

    let standalone = cerf().args(["-c", "x-y=3"]).output().expect("run cerf");
    assert_eq!(standalone.status.code(), Some(1), "{standalone:?}");
    assert!(
        String::from_utf8_lossy(&standalone.stderr).contains("not a valid identifier"),
        "{standalone:?}"
    );

    // A valid assignment still applies.
    let valid = cerf()
        .args(["-c", "OKVAR=ok; io.echo $OKVAR"])
        .output()
        .expect("run cerf");
    assert_eq!(String::from_utf8_lossy(&valid.stdout), "ok\n");
    assert_eq!(valid.status.code(), Some(0), "{valid:?}");
}

#[test]
fn background_blocks_and_pipeline_functions_inherit_unexported_state() {
    let background = cerf()
        .args([
            "-c",
            "X=unexported; if true { io.echo \"block:$X\" } & wait",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(background.status.code(), Some(0));
    assert!(
        String::from_utf8_lossy(&background.stdout).contains("block:unexported"),
        "stdout: {}",
        String::from_utf8_lossy(&background.stdout)
    );

    let function = cerf()
        .args([
            "-c",
            "X=unexported; func show { io.echo \"fn:$X\"; }; show | cat",
        ])
        .output()
        .expect("run cerf");
    assert_eq!(function.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&function.stdout),
        "fn:unexported\n",
        "stderr: {}",
        String::from_utf8_lossy(&function.stderr)
    );
}

fn interactive_prompt_session(
    directory: &std::path::Path,
    profile: &str,
    input: &str,
) -> std::process::Output {
    use std::io::Write;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let home = directory.join("home");
    std::fs::create_dir_all(&home).expect("create isolated home");
    std::fs::write(home.join(".cerfrc"), profile).expect("write isolated profile");
    let mut child = cerf()
        .current_dir(directory)
        .env("HOME", &home)
        .env("USERPROFILE", &home)
        .env("TERM", "dumb")
        .env("PS1", "")
        .env("PS2", "")
        .env_remove("PROMPT_COMMAND")
        .env_remove("CERF_PREEXEC")
        .env_remove("CERF_POSTEXEC")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn interactive cerf");
    child
        .stdin
        .take()
        .expect("interactive stdin")
        .write_all(input.as_bytes())
        .expect("write interactive commands");

    // Bound the wait so a prompt command accidentally reading the terminal
    // cannot hang the suite. These sessions produce only a few short lines.
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if child.try_wait().expect("poll interactive cerf").is_some() {
            return child.wait_with_output().expect("collect interactive cerf");
        }
        if Instant::now() >= deadline {
            let _ = child.kill();
            let output = child.wait_with_output().expect("collect timed out cerf");
            panic!("interactive prompt session timed out: {output:?}");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn script_mode_does_not_run_interactive_prompt_hooks() {
    let directory = tempfile::tempdir().expect("temporary directory");
    std::fs::write(directory.path().join(".cerfrc"), "io.echo profile-ran\n")
        .expect("write profile");
    let output = cerf()
        .args(["-c", "io.echo script"])
        .current_dir(directory.path())
        .env("HOME", directory.path())
        .env("USERPROFILE", directory.path())
        .env("PS1", "$(fs.touch prompt-ran)")
        .env("PROMPT_COMMAND", "io.echo prompt-hook-ran")
        .env("CERF_PREEXEC", "io.echo preexec-ran")
        .env("CERF_POSTEXEC", "io.echo postexec-ran")
        .output()
        .expect("run script cerf");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(output.stdout, b"script\n", "{output:?}");
    assert!(!directory.path().join("prompt-ran").exists());
}

#[test]
fn interactive_prompt_hooks_preserve_status_and_keep_mutations() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let profile = r#"
SEEN=initial
func prompt_first { io.echo "prompt:$CERF_STATUS:$SEEN"; SEEN=prompt; test.false };
func prompt_second { io.echo "prompt-second:$SEEN"; test.true };
env.declare -a 'PROMPT_COMMAND=(prompt_first prompt_second)'
CERF_PREEXEC='io.echo "pre:$CERF_STATUS"; SEEN=pre; test.false'
CERF_POSTEXEC='io.echo "post:$CERF_STATUS"; SEEN=post; test.false'
"#;
    let output = interactive_prompt_session(
        directory.path(),
        profile,
        "test.false\nio.echo \"body:$?:$SEEN\"\n",
    );

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "prompt:0:initial\nprompt-second:prompt\npre:0\npost:1\nprompt:1:post\n\
         prompt-second:prompt\npre:1\nbody:1:pre\npost:0\nprompt:0:post\n\
         prompt-second:prompt\nexit\n",
        "{output:?}"
    );
}

#[test]
fn interactive_prompt_hooks_run_once_for_complete_top_level_input() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let profile = r#"
PROMPT_COMMAND='io.echo primary'
CERF_PREEXEC='io.echo pre'
CERF_POSTEXEC='io.echo post'
"#;
    let output = interactive_prompt_session(
        directory.path(),
        profile,
        "if test.true {\nio.echo first\nio.echo second\n}\n",
    );

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "primary\npre\nfirst\nsecond\npost\nprimary\nexit\n",
        "{output:?}"
    );
}

#[test]
fn prompt_substitutions_use_null_stdin_and_isolate_shell_state() {
    let directory = tempfile::tempdir().expect("temporary directory");
    std::fs::create_dir(directory.path().join("sub")).expect("create child directory");
    let profile = r#"
X=parent
func render_prompt {
    io.read ignored
    io.echo "$X" > prompt-snapshot
    X=child
    dir.cd sub
    io.echo '$(fs.touch reparsed-marker)'
};
PS1='$(render_prompt)'
"#;
    let output = interactive_prompt_session(
        directory.path(),
        profile,
        "io.echo \"body:$X\"\nfs.touch parent-directory\n",
    );

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout).replace("\r\n", "\n"),
        "$(fs.touch reparsed-marker)body:parent\n$(fs.touch reparsed-marker)$(fs.touch reparsed-marker)exit\n",
        "{output:?}"
    );
    assert_eq!(
        std::fs::read_to_string(directory.path().join("prompt-snapshot"))
            .expect("prompt command inherited the profile function and unexported variable")
            .trim_end(),
        "parent"
    );
    assert!(directory.path().join("parent-directory").exists());
    assert!(!directory.path().join("sub/parent-directory").exists());
    assert!(!directory.path().join("reparsed-marker").exists());
    assert!(!directory.path().join("sub/reparsed-marker").exists());
}

#[cfg(unix)]
#[test]
fn external_prompt_command_receives_previous_status_and_current_directory() {
    use std::os::unix::fs::PermissionsExt;

    let directory = tempfile::tempdir().expect("temporary directory");
    let manager = directory.path().join("prompt-fixture");
    std::fs::write(
        &manager,
        "#!/bin/sh\nprintf '%s|%s\\n' \"$1\" \"$2\" >> \"$PROMPT_LOG\"\n\
         printf '\\033[32mλ\\033[0m\\n\\n'\n",
    )
    .expect("write prompt manager fixture");
    std::fs::set_permissions(&manager, std::fs::Permissions::from_mode(0o755))
        .expect("make prompt fixture executable");
    std::fs::create_dir(directory.path().join("sub")).expect("create child directory");
    let profile = format!(
        "PATH='{}':$PATH\nenv.declare -x 'PROMPT_LOG={}'\n\
         PS1='$(prompt-fixture $CERF_STATUS $PWD)'\n",
        directory.path().display(),
        directory.path().join("manager.log").display()
    );
    let output = interactive_prompt_session(directory.path(), &profile, "test.false\ndir.cd sub\n");

    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let log = std::fs::read_to_string(directory.path().join("manager.log"))
        .expect("external prompt manager was invoked");
    let cwd = directory
        .path()
        .canonicalize()
        .expect("canonical directory");
    assert_eq!(
        log,
        format!(
            "0|{}\n1|{}\n0|{}\n",
            cwd.display(),
            cwd.display(),
            cwd.join("sub").display()
        ),
        "{output:?}"
    );
}

fn run_cerf_with_stdin(script: &str, input: &[u8]) -> std::process::Output {
    use std::io::Write as _;
    use std::process::Stdio;

    let mut child = cerf()
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn cerf");
    let mut stdin = child.stdin.take().expect("stdin");
    if let Err(error) = stdin.write_all(input) {
        assert_eq!(
            error.kind(),
            std::io::ErrorKind::BrokenPipe,
            "write stdin: {error}"
        );
    }
    drop(stdin);
    child.wait_with_output().expect("wait for cerf")
}

#[test]
fn data_json_validate_uses_a_dedicated_invalid_document_status() {
    let valid = run_cerf_with_stdin("data.json.validate", br#"{"ok":true}"#);
    assert_eq!(valid.status.code(), Some(0));
    assert!(valid.stdout.is_empty());

    let invalid_inputs: &[&[u8]] = &[b"{]", br#"{"a":1,"a":2}"#, b"true false"];
    for &invalid in invalid_inputs {
        let output = run_cerf_with_stdin("data.json.validate", invalid);
        assert_eq!(output.status.code(), Some(3), "input was {invalid:?}");
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("invalid JSON"));
    }
}

#[test]
fn data_json_validate_reads_files_and_keeps_io_errors_separate() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let file = directory.path().join("document.json");
    std::fs::write(&file, "\n[1, 2]\n").expect("write JSON");

    let output = cerf()
        .args(["-c", &format!("data.json.validate '{}'", file.display())])
        .output()
        .expect("run cerf");
    assert_eq!(output.status.code(), Some(0));

    let missing = cerf()
        .args([
            "-c",
            &format!(
                "data.json.validate '{}/missing.json'",
                directory.path().display()
            ),
        ])
        .output()
        .expect("run cerf");
    assert_eq!(missing.status.code(), Some(1));
    assert!(missing.stdout.is_empty());

    let usage = run_cerf_with_stdin("data.json.validate --unknown", b"{}");
    assert_eq!(usage.status.code(), Some(2));
}

#[test]
fn data_json_get_reads_nested_values_and_quotes_keys() {
    let output = run_cerf_with_stdin("data.json.get 'a[0].b'", br#"{"a":[{"b":"x"}],"empty":""}"#);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"\"x\"\n");

    let output = run_cerf_with_stdin(
        r#"data.json.get '["key.with.dots"]'"#,
        br#"{"key.with.dots":true}"#,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"true\n");

    let output = run_cerf_with_stdin("data.json.get '$'", b"[1,2]");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"[1,2]\n");
}

#[test]
fn data_json_get_raw_decodes_strings_and_leaves_other_types_as_json() {
    let output = run_cerf_with_stdin(
        "data.json.get --raw message",
        br#"{"message":"line one\nline two"}"#,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"line one\nline two\n");

    let output = run_cerf_with_stdin("data.json.get --raw n", br#"{"n":1.0}"#);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"1.0\n");
}

#[test]
fn data_json_get_defaults_only_cover_absent_paths() {
    let output = run_cerf_with_stdin(
        "data.json.get --default fallback missing",
        br#"{"present":1}"#,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"fallback\n");

    let output = run_cerf_with_stdin(
        "data.json.get --raw --default '' missing",
        br#"{"present":1}"#,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"\n");

    let output = run_cerf_with_stdin(
        "data.json.get --default fallback scalar.child",
        br#"{"scalar":1}"#,
    );
    assert_eq!(output.status.code(), Some(4));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("expected object"));
}

#[test]
fn data_json_get_keeps_usage_invalid_and_missing_failures_distinct() {
    let missing = run_cerf_with_stdin("data.json.get a.b", b"{}");
    assert_eq!(missing.status.code(), Some(4));
    assert!(missing.stdout.is_empty());

    let invalid = run_cerf_with_stdin("data.json.get a", b"{]");
    assert_eq!(invalid.status.code(), Some(3));
    assert!(invalid.stdout.is_empty());

    let bad_path = run_cerf_with_stdin("data.json.get 'a['", b"{}");
    assert_eq!(bad_path.status.code(), Some(2));
    assert!(bad_path.stdout.is_empty());

    let usage = run_cerf_with_stdin("data.json.get", b"{}");
    assert_eq!(usage.status.code(), Some(2));
}

#[test]
fn data_json_has_prints_booleans_for_existing_missing_and_wrong_type_paths() {
    let present = run_cerf_with_stdin("data.json.has 'a[0].b'", br#"{"a":[{"b":null}]}"#);
    assert_eq!(present.status.code(), Some(0));
    assert_eq!(present.stdout, b"true\n");

    let missing = run_cerf_with_stdin("data.json.has a.b", br#"{"a":{}}"#);
    assert_eq!(missing.status.code(), Some(0));
    assert_eq!(missing.stdout, b"false\n");

    let wrong_type = run_cerf_with_stdin("data.json.has a.b", br#"{"a":1}"#);
    assert_eq!(wrong_type.status.code(), Some(0));
    assert_eq!(wrong_type.stdout, b"false\n");

    let root = run_cerf_with_stdin("data.json.has '$'", b"null");
    assert_eq!(root.status.code(), Some(0));
    assert_eq!(root.stdout, b"true\n");
}

#[test]
fn data_json_has_quiet_uses_exit_status_without_output() {
    let present = run_cerf_with_stdin("data.json.has --quiet a", br#"{"a":false}"#);
    assert_eq!(present.status.code(), Some(0));
    assert!(present.stdout.is_empty());

    let absent = run_cerf_with_stdin("data.json.has --quiet missing", b"{}");
    assert_eq!(absent.status.code(), Some(4));
    assert!(absent.stdout.is_empty());
    assert!(absent.stderr.is_empty());

    let invalid = run_cerf_with_stdin("data.json.has --quiet a", b"{]");
    assert_eq!(invalid.status.code(), Some(3));
    assert!(!invalid.stderr.is_empty());

    let bad_path = run_cerf_with_stdin("data.json.has 'a['", b"{}");
    assert_eq!(bad_path.status.code(), Some(2));
}

#[test]
fn data_json_merge_layers_files_and_stdin_with_merge_patch_semantics() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let defaults = directory.path().join("default.json");
    let local = directory.path().join("local.json");
    std::fs::write(
        &defaults,
        br#"{"host":"localhost","port":80,"limits":{"min":1}}"#,
    )
    .expect("write defaults");
    std::fs::write(&local, br#"{"port":8080,"limits":{"max":5}}"#).expect("write local");

    let command = format!(
        "data.json.merge '{}' '{}' -",
        defaults.display(),
        local.display()
    );
    let output = run_cerf_with_stdin(
        &command,
        br#"{"port":null,"limits":{"min":null},"name":"env"}"#,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(
        output.stdout,
        b"{\"host\":\"localhost\",\"limits\":{\"max\":5},\"name\":\"env\"}\n"
    );
}

#[test]
fn data_json_merge_replaces_non_objects_and_reports_bad_layers() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let base = directory.path().join("base.json");
    let array = directory.path().join("array.json");
    let invalid = directory.path().join("invalid.json");
    std::fs::write(&base, br#"{"items":[1,2]}"#).expect("write base");
    std::fs::write(&array, br#"{"items":[3]}"#).expect("write array");
    std::fs::write(&invalid, b"{]").expect("write invalid");

    let command = format!("data.json.merge '{}' '{}'", base.display(), array.display());
    let output = run_cerf_with_stdin(&command, b"");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"items\":[3]}\n");

    let command = format!(
        "data.json.merge '{}' '{}'",
        base.display(),
        invalid.display()
    );
    let output = run_cerf_with_stdin(&command, b"");
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
    assert!(String::from_utf8_lossy(&output.stderr).contains("invalid.json"));

    let duplicate_stdin = run_cerf_with_stdin("data.json.merge - -", b"{}");
    assert_eq!(duplicate_stdin.status.code(), Some(2));

    let missing_layer = run_cerf_with_stdin("data.json.merge '{}'", b"");
    assert_eq!(missing_layer.status.code(), Some(2));
}

#[test]
fn data_json_set_inserts_strings_unless_json_is_requested() {
    let output = run_cerf_with_stdin("data.json.set flag true", b"{}");
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"flag\":\"true\"}\n");

    let output = run_cerf_with_stdin("data.json.set --json n -1", br#"{"n":0}"#);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"n\":-1}\n");

    let output = run_cerf_with_stdin("data.json.set --json a[1] '{\"x\":true}'", br#"{"a":[0]}"#);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"a\":[0,{\"x\":true}]}\n");
}

#[test]
fn data_json_set_replaces_the_root_and_preserves_order() {
    let output = run_cerf_with_stdin(
        r#"data.json.set --json '$' '{"new":1}'"#,
        br#"{"old":[1,2]}"#,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"new\":1}\n");

    let output = run_cerf_with_stdin("data.json.set b changed", br#"{"a":1,"b":"old","c":3}"#);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"a\":1,\"b\":\"changed\",\"c\":3}\n");
}

#[test]
fn data_json_set_refuses_implicit_scalar_replacement_and_array_gaps() {
    let scalar = run_cerf_with_stdin("data.json.set a.b x", br#"{"a":1}"#);
    assert_eq!(scalar.status.code(), Some(4));
    assert!(scalar.stdout.is_empty());

    let gap = run_cerf_with_stdin("data.json.set a[1].x x", br#"{"a":[]}"#);
    assert_eq!(gap.status.code(), Some(4));
    assert!(gap.stdout.is_empty());

    let invalid = run_cerf_with_stdin("data.json.set a x", b"{]");
    assert_eq!(invalid.status.code(), Some(3));

    let bad_value = run_cerf_with_stdin("data.json.set --json a '{]'", b"{]");
    assert_eq!(bad_value.status.code(), Some(2));
}

#[test]
fn data_json_del_removes_members_and_compacts_arrays() {
    let output = run_cerf_with_stdin("data.json.del b", br#"{"a":1,"b":"old","c":3}"#);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"a\":1,\"c\":3}\n");

    let output = run_cerf_with_stdin("data.json.del 'a[1]'", br#"{"a":[0,1,2]}"#);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"{\"a\":[0,2]}\n");
}

#[test]
fn data_json_del_reports_missing_and_wrong_types_but_can_ignore_a_missing_leaf() {
    let missing = run_cerf_with_stdin("data.json.del a.b", br#"{"a":{}}"#);
    assert_eq!(missing.status.code(), Some(4));
    assert!(missing.stdout.is_empty());

    let ignored = run_cerf_with_stdin(
        "data.json.del --ignore-missing a.b",
        br#"{"a":{"keep":true}}"#,
    );
    assert_eq!(ignored.status.code(), Some(0));
    assert_eq!(ignored.stdout, b"{\"a\":{\"keep\":true}}\n");

    let parent = run_cerf_with_stdin("data.json.del --ignore-missing a.b", br#"{"a":1}"#);
    assert_eq!(parent.status.code(), Some(4));

    let root = run_cerf_with_stdin("data.json.del '$'", br#"{"a":1}"#);
    assert_eq!(root.status.code(), Some(4));

    let invalid = run_cerf_with_stdin("data.json.del a", b"{]");
    assert_eq!(invalid.status.code(), Some(3));
}

#[test]
fn data_json_fmt_pretty_prints_minifies_and_sorts() {
    let document = br#"{"z":{"b":1,"a":[true,false]},"a":3}"#;
    let pretty = run_cerf_with_stdin("data.json.fmt", document);
    assert_eq!(pretty.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(pretty.stdout).expect("UTF-8"),
        "{\n  \"z\": {\n    \"b\": 1,\n    \"a\": [\n      true,\n      false\n    ]\n  },\n  \"a\": 3\n}\n"
    );

    let minified = run_cerf_with_stdin("data.json.fmt --minify --sort-keys", document);
    assert_eq!(minified.status.code(), Some(0));
    assert_eq!(
        minified.stdout,
        b"{\"a\":3,\"z\":{\"a\":[true,false],\"b\":1}}\n"
    );

    let invalid = run_cerf_with_stdin("data.json.fmt", b"{]");
    assert_eq!(invalid.status.code(), Some(3));
    assert!(invalid.stdout.is_empty());
}

#[test]
fn data_json_fmt_reads_a_file_and_honors_redirects() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let input = directory.path().join("input.json");
    let output = directory.path().join("output.json");
    std::fs::write(&input, "{\n  \"b\": 2, \"a\": 1\n}\n").expect("write input");
    let script = format!(
        "data.json.fmt --sort-keys '{}' > '{}'",
        input.display(),
        output.display()
    );
    let result = cerf().args(["-c", &script]).output().expect("run cerf");
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        std::fs::read_to_string(output).expect("formatted output"),
        "{\n  \"a\": 1,\n  \"b\": 2\n}\n"
    );
}

#[test]
fn data_json_commands_compose_through_pipes() {
    let output = run_cerf_with_stdin(
        "data.json.set --json 'a[1]' '{\"name\":\"new\"}' | data.json.fmt --minify --sort-keys | data.json.get --raw 'a[1].name'",
        br#"{"a":[{"name":"old"}]}"#,
    );
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(output.stdout, b"new\n");
}

#[test]
fn data_json_resource_limit_is_distinct_from_invalid_json() {
    let allowed = format!("{}0{}", "[".repeat(256), "]".repeat(256));
    let valid = run_cerf_with_stdin("data.json.validate", allowed.as_bytes());
    assert_eq!(valid.status.code(), Some(0));

    let too_deep = format!("{}0{}", "[".repeat(257), "]".repeat(257));
    let resource = run_cerf_with_stdin("data.json.validate", too_deep.as_bytes());
    assert_eq!(resource.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&resource.stderr).contains("nesting exceeds 256"));

    let encoding = run_cerf_with_stdin("data.json.validate", b"\"\xff\"");
    assert_eq!(encoding.status.code(), Some(3));
}
