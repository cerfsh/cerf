use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

/// Expand a leading `~` to the home directory.
///
/// The rest of the path is deliberately left alone: collapsing `..` here
/// would resolve it lexically, while the kernel resolves it after following
/// symlinks (`link/../file` can name a different file than `file`). Redirect
/// targets and command paths must let the OS do the resolution.
pub fn expand_home(path_str: &str) -> PathBuf {
    if path_str == "~" {
        if let Some(home) = dirs::home_dir() {
            return home;
        }
    } else if (path_str.starts_with("~/") || path_str.starts_with("~\\"))
        && let Some(home) = dirs::home_dir()
    {
        return home.join(&path_str[2..]);
    }
    Path::new(path_str).to_path_buf()
}

/// Expand an unquoted leading `~` to a string, or return `None` when the
/// value does not start with a tilde prefix.
pub fn expand_tilde(value: &str) -> Option<String> {
    if value == "~" || value.starts_with("~/") || (cfg!(windows) && value.starts_with("~\\")) {
        Some(expand_home(value).to_string_lossy().into_owned())
    } else {
        None
    }
}

/// Collapse `.` and `..` components without consulting the filesystem.
///
/// Leading `..` components are retained for relative paths. Absolute paths
/// stay at their root when `..` would move above it. This is intended for
/// lexical path utilities; filesystem operations should keep using the
/// original path so symlink resolution remains the operating system's job.
pub fn normalize_lexical(path: &Path) -> PathBuf {
    let has_root = path.has_root();
    let mut normalized = PathBuf::new();

    for component in path.components() {
        match component {
            Component::Prefix(prefix) => normalized.push(prefix.as_os_str()),
            Component::RootDir => normalized.push(component.as_os_str()),
            Component::CurDir => {}
            Component::ParentDir => {
                if normalized.file_name().is_some() {
                    normalized.pop();
                } else if !has_root {
                    normalized.push("..");
                }
            }
            Component::Normal(part) => normalized.push(part),
        }
    }

    if normalized.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        normalized
    }
}

/// Resolve `path` against an absolute working directory and normalize it
/// lexically. This does not require the target to exist.
pub fn absolute(path: &Path, cwd: &Path) -> Result<PathBuf, String> {
    if !cwd.is_absolute() {
        return Err("working directory is not absolute".to_string());
    }

    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        cwd.join(path)
    };
    let normalized = normalize_lexical(&joined);
    if normalized.is_absolute() {
        Ok(normalized)
    } else {
        Err("path cannot be resolved against the working directory".to_string())
    }
}

/// Return a lexical path from `from` to `target`, resolving both operands
/// against the same absolute working directory.
pub fn relative(target: &Path, from: &Path, cwd: &Path) -> Result<PathBuf, String> {
    let target = absolute(target, cwd)?;
    let from = absolute(from, cwd)?;
    if !same_root(&target, &from) {
        return Err("paths do not share the same root".to_string());
    }

    let target_parts = normal_components(&target);
    let from_parts = normal_components(&from);
    let common = target_parts
        .iter()
        .zip(&from_parts)
        .take_while(|(target, from)| components_equal(target, from))
        .count();

    let mut relative = PathBuf::new();
    for _ in common..from_parts.len() {
        relative.push("..");
    }
    for part in &target_parts[common..] {
        relative.push(part);
    }

    if relative.as_os_str().is_empty() {
        relative.push(".");
    }
    Ok(relative)
}

/// Join relative components beneath `base`, rejecting any component that
/// would leave the base lexically. This does not protect against symlinks.
pub fn safe_join(base: &Path, parts: &[PathBuf], cwd: &Path) -> Result<PathBuf, String> {
    let base = normalize_lexical(base);
    let absolute_base = absolute(&base, cwd)?;
    let has_root = base.has_root();
    let mut relative_stack = lexical_stack(&base);
    let mut absolute_stack = lexical_stack(&absolute_base);
    let base_len = absolute_stack.len();

    for part in parts {
        for component in part.components() {
            match component {
                Component::Prefix(_) | Component::RootDir => {
                    return Err("path components must be relative".to_string());
                }
                Component::CurDir => {}
                Component::ParentDir => {
                    match relative_stack.last() {
                        Some(LexicalPart::Normal(_)) => {
                            relative_stack.pop();
                        }
                        _ if !has_root => relative_stack.push(LexicalPart::ParentDir),
                        _ => {}
                    }
                    if matches!(absolute_stack.last(), Some(LexicalPart::Normal(_))) {
                        absolute_stack.pop();
                    }
                    if absolute_stack.len() < base_len {
                        return Err("joined path escapes its base".to_string());
                    }
                }
                Component::Normal(value) => {
                    let value = value.to_os_string();
                    relative_stack.push(LexicalPart::Normal(value.clone()));
                    absolute_stack.push(LexicalPart::Normal(value));
                }
            }
        }
    }

    let mut joined = PathBuf::new();
    for part in relative_stack {
        match part {
            LexicalPart::Prefix(value)
            | LexicalPart::RootDir(value)
            | LexicalPart::Normal(value) => joined.push(value),
            LexicalPart::ParentDir => joined.push(".."),
        }
    }

    if joined.as_os_str().is_empty() {
        Ok(PathBuf::from("."))
    } else {
        Ok(joined)
    }
}

enum LexicalPart {
    Prefix(OsString),
    RootDir(OsString),
    Normal(OsString),
    ParentDir,
}

fn lexical_stack(path: &Path) -> Vec<LexicalPart> {
    path.components()
        .filter_map(|component| match component {
            Component::Prefix(value) => Some(LexicalPart::Prefix(value.as_os_str().to_os_string())),
            Component::RootDir => Some(LexicalPart::RootDir(component.as_os_str().to_os_string())),
            Component::Normal(value) => Some(LexicalPart::Normal(value.to_os_string())),
            Component::ParentDir => Some(LexicalPart::ParentDir),
            Component::CurDir => None,
        })
        .collect()
}

fn same_root(left: &Path, right: &Path) -> bool {
    let root = |path: &Path| {
        let mut prefix = None;
        let mut has_root = false;
        for component in path.components() {
            match component {
                Component::Prefix(value) => prefix = Some(value.as_os_str().to_os_string()),
                Component::RootDir => has_root = true,
                Component::CurDir | Component::ParentDir | Component::Normal(_) => break,
            }
        }
        (prefix, has_root)
    };

    let (left_prefix, left_has_root) = root(left);
    let (right_prefix, right_has_root) = root(right);
    prefixes_match(left_prefix.as_ref(), right_prefix.as_ref()) && left_has_root == right_has_root
}

fn prefixes_match(left: Option<&OsString>, right: Option<&OsString>) -> bool {
    match (left, right) {
        (None, None) => true,
        (Some(left), Some(right)) => prefixes_equal(left, right),
        _ => false,
    }
}

#[cfg(windows)]
fn prefixes_equal(left: &OsString, right: &OsString) -> bool {
    left.to_string_lossy()
        .eq_ignore_ascii_case(&right.to_string_lossy())
}

#[cfg(not(windows))]
fn prefixes_equal(left: &OsString, right: &OsString) -> bool {
    left == right
}

#[cfg(windows)]
fn components_equal(left: &OsString, right: &OsString) -> bool {
    left == right
        || left
            .to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
}

#[cfg(not(windows))]
fn components_equal(left: &OsString, right: &OsString) -> bool {
    left == right
}

fn normal_components(path: &Path) -> Vec<OsString> {
    path.components()
        .filter_map(|component| match component {
            Component::Normal(value) => Some(value.to_os_string()),
            _ => None,
        })
        .collect()
}

pub fn find_executable(cmd: &str) -> Option<PathBuf> {
    let path_var = std::env::var("PATH").ok();
    let pathext_var = std::env::var("PATHEXT").ok();
    find_executables(cmd, path_var.as_deref(), pathext_var.as_deref(), false)
        .into_iter()
        .next()
}

pub fn find_executables(
    cmd: &str,
    path_var: Option<&str>,
    pathext_var: Option<&str>,
    all: bool,
) -> Vec<PathBuf> {
    if cmd.is_empty() {
        return Vec::new();
    }

    let mut matches = Vec::new();

    // 1. If it has a separator, check it directly.
    if cmd.contains('/') || (cfg!(windows) && cmd.contains('\\')) {
        let cmd_path = expand_home(cmd);
        collect_path_matches(cmd_path, pathext_var, all, &mut matches);
        return matches;
    }

    // 2. Search PATH.
    #[cfg(windows)]
    let mut path_entries = Vec::new();
    if let Some(paths) = path_var
        && !paths.is_empty()
    {
        for dir in std::env::split_paths(paths) {
            #[cfg(unix)]
            let dir = if dir.as_os_str().is_empty() {
                PathBuf::from(".")
            } else {
                dir
            };
            #[cfg(windows)]
            if dir.as_os_str().is_empty() {
                continue;
            }
            #[cfg(windows)]
            path_entries.push(dir.clone());

            collect_path_matches(dir.join(cmd), pathext_var, all, &mut matches);
            if !all && !matches.is_empty() {
                return matches;
            }
        }
    }

    // 3. Search current directory on Windows (traditional behavior).
    #[cfg(windows)]
    {
        if let Ok(cwd) = std::env::current_dir() {
            let cwd_in_path = path_entries
                .iter()
                .any(|entry| same_file::is_same_file(entry, &cwd).unwrap_or(false));
            if !cwd_in_path {
                collect_path_matches(cwd.join(cmd), pathext_var, all, &mut matches);
            }
        }
    }

    matches
}

#[cfg(unix)]
fn is_executable_file(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;

    // A non-executable file earlier in PATH must not shadow a real
    // executable later in the list.
    let Ok(metadata) = p.metadata() else {
        return false;
    };
    if !metadata.is_file() {
        return false;
    }
    #[cfg(not(target_os = "android"))]
    let access_result = nix::unistd::faccessat(
        nix::fcntl::AT_FDCWD,
        p,
        nix::unistd::AccessFlags::X_OK,
        nix::fcntl::AtFlags::AT_EACCESS,
    );
    #[cfg(target_os = "android")]
    let access_result = nix::unistd::access(p, nix::unistd::AccessFlags::X_OK);

    match access_result {
        Ok(()) => true,
        Err(nix::errno::Errno::ENOSYS) => metadata.permissions().mode() & 0o111 != 0,
        Err(_) => false,
    }
}

#[cfg(unix)]
fn collect_path_matches(
    p: PathBuf,
    _pathext_var: Option<&str>,
    _all: bool,
    matches: &mut Vec<PathBuf>,
) {
    if is_executable_file(&p) {
        matches.push(p);
    }
}

#[cfg(windows)]
fn collect_path_matches(
    p: PathBuf,
    pathext_var: Option<&str>,
    all: bool,
    matches: &mut Vec<PathBuf>,
) {
    let pathext = pathext_var.unwrap_or(".COM;.EXE;.BAT;.CMD");
    let mut pathext_list: Vec<String> = Vec::new();
    for ext in pathext.split(';').filter(|s| !s.is_empty()) {
        let normalized = if ext.starts_with('.') {
            ext.to_uppercase()
        } else {
            format!(".{}", ext.to_uppercase())
        };
        if !pathext_list.contains(&normalized) {
            pathext_list.push(normalized);
        }
    }

    // 1. If it already has an extension that's in PATHEXT, try it as is first.
    let mut checked_as_is = false;
    if let Some(ext) = p.extension() {
        let ext_dot = format!(".{}", ext.to_string_lossy().to_uppercase());
        if pathext_list.iter().any(|e| e == &ext_dot) {
            checked_as_is = true;
            if p.is_file() {
                matches.push(p.clone());
                if !all {
                    return;
                }
            }
        }
    }

    // 2. Try appending extensions from PATHEXT.
    for ext in &pathext_list {
        let mut os_str = p.clone().into_os_string();
        os_str.push(ext);
        let p_ext = PathBuf::from(os_str);

        if p_ext.is_file() {
            matches.push(p_ext);
            if !all {
                return;
            }
        }
    }

    // 3. Fallback: try as-is only if we didn't already try it in step 1.
    // This handles extensionless files (though they might fail to exec).
    if !checked_as_is && p.is_file() {
        matches.push(p);
    }
}

#[cfg(not(any(unix, windows)))]
fn collect_path_matches(
    p: PathBuf,
    _pathext_var: Option<&str>,
    _all: bool,
    matches: &mut Vec<PathBuf>,
) {
    if p.is_file() {
        matches.push(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexical_normalization_collapses_current_and_parent_components() {
        assert_eq!(
            normalize_lexical(Path::new("alpha/./beta/../gamma")),
            PathBuf::from("alpha/gamma")
        );
        assert_eq!(
            normalize_lexical(Path::new("../../alpha/../beta")),
            PathBuf::from("../../beta")
        );
    }

    #[test]
    fn lexical_normalization_stays_at_the_filesystem_root() {
        let cwd = std::env::current_dir().expect("current directory");
        let mut root = PathBuf::new();
        for component in cwd.components() {
            match component {
                Component::Prefix(prefix) => root.push(prefix.as_os_str()),
                Component::RootDir => root.push(component.as_os_str()),
                _ => break,
            }
        }

        let mut above_root = root.clone();
        above_root.push("..");
        above_root.push("..");
        above_root.push("child");
        assert_eq!(normalize_lexical(&above_root), root.join("child"));
    }

    #[test]
    fn absolute_resolves_relative_paths_against_the_supplied_directory() {
        let cwd = std::env::current_dir().expect("current directory");
        assert_eq!(
            absolute(Path::new("alpha/../beta"), &cwd).expect("absolute path"),
            normalize_lexical(&cwd.join("beta"))
        );
    }

    #[test]
    fn relative_paths_are_computed_from_the_shared_components() {
        let cwd = std::env::current_dir().expect("current directory");
        assert_eq!(
            relative(Path::new("alpha/beta"), Path::new("alpha/gamma"), &cwd)
                .expect("relative path"),
            PathBuf::from("../beta")
        );
        assert_eq!(
            relative(Path::new("alpha/beta"), Path::new("alpha/beta"), &cwd).expect("same path"),
            PathBuf::from(".")
        );
    }

    #[test]
    fn safe_join_accepts_internal_parent_components() {
        let cwd = std::env::current_dir().expect("current directory");
        let parts = [PathBuf::from("child/../file")];
        assert_eq!(
            safe_join(Path::new("base"), &parts, &cwd).expect("safe join"),
            PathBuf::from("base/file")
        );
    }

    #[test]
    fn safe_join_rejects_escape_and_rooted_components() {
        let cwd = std::env::current_dir().expect("current directory");
        assert!(safe_join(Path::new("base"), &[PathBuf::from("../base/file")], &cwd).is_err());
        assert!(
            safe_join(
                Path::new("base"),
                &[PathBuf::from(std::path::MAIN_SEPARATOR.to_string())],
                &cwd
            )
            .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn relative_paths_reject_different_windows_drives() {
        let cwd = std::env::current_dir().expect("current directory");
        assert!(relative(Path::new(r"C:\alpha"), Path::new(r"D:\alpha"), &cwd).is_err());
        assert!(
            relative(
                Path::new(r"\\server\share-a\alpha"),
                Path::new(r"\\server\share-b\alpha"),
                &cwd
            )
            .is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn relative_paths_match_drive_letters_without_case() {
        let cwd = std::env::current_dir().expect("current directory");
        assert_eq!(
            relative(
                Path::new(r"c:\alpha\beta"),
                Path::new(r"C:\alpha\gamma"),
                &cwd
            )
            .expect("relative path"),
            PathBuf::from("..").join("beta")
        );
    }

    #[cfg(windows)]
    #[test]
    fn relative_paths_match_normal_components_without_case() {
        let cwd = std::env::current_dir().expect("current directory");
        assert_eq!(
            relative(
                Path::new(r"C:\Alpha\target"),
                Path::new(r"C:\alpha\from"),
                &cwd
            )
            .expect("relative path"),
            PathBuf::from("..").join("target")
        );
    }

    #[cfg(unix)]
    #[test]
    fn find_executables_searches_path_direct_paths_and_respects_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("temporary directory");
        let first = dir.path().join("first");
        let second = dir.path().join("second");
        std::fs::create_dir(&first).expect("first dir");
        std::fs::create_dir(&second).expect("second dir");

        std::fs::create_dir(first.join("cmd")).expect("directory shadowing command");
        let nonexec = first.join("plain");
        std::fs::write(&nonexec, b"not executable\n").expect("write plain");

        let cmd1 = first.join("cmd");
        // Put executable in second and another executable named sub in first
        let sub1 = first.join("sub");
        let sub2 = second.join("sub");
        std::fs::write(&sub1, b"#!/bin/sh\n").expect("write sub1");
        std::fs::write(&sub2, b"#!/bin/sh\n").expect("write sub2");
        std::fs::set_permissions(&sub1, std::fs::Permissions::from_mode(0o755)).expect("chmod");
        std::fs::set_permissions(&sub2, std::fs::Permissions::from_mode(0o755)).expect("chmod");

        let path_val = format!("{}:{}", first.display(), second.display());
        assert_eq!(
            find_executables("sub", Some(&path_val), None, false),
            vec![sub1.clone()]
        );
        assert_eq!(
            find_executables("sub", Some(&path_val), None, true),
            vec![sub1.clone(), sub2]
        );
        assert!(find_executables("cmd", Some(&path_val), None, false).is_empty());
        assert!(find_executables("plain", Some(&path_val), None, false).is_empty());
        assert!(find_executables("", Some(&path_val), None, false).is_empty());
        assert!(find_executables("sub", Some(""), None, false).is_empty());
        assert!(find_executables("sub", None, None, false).is_empty());

        let direct = sub1.to_string_lossy().to_string();
        assert_eq!(find_executables(&direct, None, None, false), vec![sub1]);
        assert!(find_executables(&cmd1.to_string_lossy(), None, None, false).is_empty());
        assert!(find_executables(&nonexec.to_string_lossy(), None, None, false).is_empty());
    }
}
