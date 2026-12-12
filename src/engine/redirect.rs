use std::fs::{File, OpenOptions};

use super::expand::expand_arg;
use super::path::expand_home;
use crate::engine::state::ShellState;
use crate::parser::{Redirect, RedirectKind};

/// Open a file for an output redirect.
pub fn open_stdout_redirect(redirect: &Redirect, path: &str) -> Result<File, String> {
    match redirect.kind {
        RedirectKind::StdoutOverwrite => {
            let path = expand_home(path);
            File::create(&path).map_err(|e| format!("cerf: {}: {}", path.display(), e))
        }
        RedirectKind::StdoutAppend => {
            let path = expand_home(path);
            OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)
                .map_err(|e| format!("cerf: {}: {}", path.display(), e))
        }
        _ => Err("not a stdout redirect".to_string()),
    }
}

/// Open a file for an input redirect.
pub fn open_stdin_redirect(path: &str) -> Result<File, String> {
    let path = expand_home(path);
    File::open(&path).map_err(|e| format!("cerf: {}: {}", path.display(), e))
}

/// One already-opened redirection, in source order.
pub struct PreparedRedirect {
    /// Descriptor being replaced.
    pub fd: i32,
    pub source: RedirectSource,
}

pub enum RedirectSource {
    File(File),
    /// `dup2(target, fd)`.
    Dup(i32),
}

/// Expand and open every redirect from left to right.
///
/// All files are opened even when the same descriptor is redirected more than
/// once (`cmd >a >b` truncates both, then leaves stdout on `b`), matching
/// POSIX redirection order. The caller applies the returned list in order.
pub fn prepare_redirects(
    redirects: &[Redirect],
    state: &mut ShellState,
) -> Result<Vec<PreparedRedirect>, String> {
    let mut prepared = Vec::with_capacity(redirects.len());
    for redirect in redirects {
        match redirect.kind {
            RedirectKind::FdDup => {
                let target = redirect.file.value.parse::<i32>().map_err(|_| {
                    format!(
                        "cerf: redirect: invalid file descriptor '{}'",
                        redirect.file.value
                    )
                })?;
                prepared.push(PreparedRedirect {
                    fd: redirect.fd,
                    source: RedirectSource::Dup(target),
                });
            }
            RedirectKind::StdoutOverwrite | RedirectKind::StdoutAppend => {
                let path = expand_arg(&redirect.file, state);
                prepared.push(PreparedRedirect {
                    fd: redirect.fd,
                    source: RedirectSource::File(open_stdout_redirect(redirect, &path)?),
                });
            }
            RedirectKind::StdinFrom => {
                let path = expand_arg(&redirect.file, state);
                prepared.push(PreparedRedirect {
                    fd: redirect.fd,
                    source: RedirectSource::File(open_stdin_redirect(&path)?),
                });
            }
        }
    }
    Ok(prepared)
}

/// Open and close redirect files without changing any descriptor.
///
/// Used for commands that consist only of assignments: `VAR=x > file` still
/// creates/truncates `file` in a real shell.
pub fn touch_redirect_files(redirects: &[Redirect], state: &mut ShellState) -> Result<(), String> {
    drop(prepare_redirects(redirects, state)?);
    Ok(())
}
