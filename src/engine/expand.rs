use crate::engine::state::ShellState;
use crate::parser::{Arg, WordPart, expand_vars_in_state, has_unquoted_tilde_prefix};

use super::execution::execute_capture;

/// Expand one argument to a plain string, running command substitutions.
pub fn expand_arg(arg: &Arg, state: &mut ShellState) -> String {
    if arg.parts.is_empty() {
        return arg.value.clone();
    }

    let mut result = String::with_capacity(arg.value.len());
    for part in &arg.parts {
        if let Some(body) = &part.command {
            let (output, status) = execute_capture(body, state);
            state.last_substitution_status = Some(status);
            result.push_str(&output);
        } else if part.expand {
            result.push_str(&expand_vars_in_state(&part.text, state));
        } else {
            result.push_str(&part.text);
        }
    }

    if has_unquoted_tilde_prefix(arg)
        && let Some(expanded) = crate::engine::path::expand_tilde(&result)
    {
        result = expanded;
    }
    result
}

/// Expand every argument once, preserving quoting metadata for globbing.
///
/// Captured substitution output becomes literal data (`expand = false`) while
/// keeping the part's glob flag, so unquoted `$()` output still globs.
pub fn expand_args(args: &[Arg], state: &mut ShellState) -> Vec<Arg> {
    args.iter().map(|arg| expand_one(arg, state)).collect()
}

fn expand_one(arg: &Arg, state: &mut ShellState) -> Arg {
    if arg.parts.is_empty() {
        return Arg {
            value: arg.value.clone(),
            quoted: arg.quoted,
            parts: Vec::new(),
        };
    }

    let mut parts: Vec<WordPart> = Vec::new();
    for part in &arg.parts {
        let (text, expand, glob) = if let Some(body) = &part.command {
            let (output, status) = execute_capture(body, state);
            state.last_substitution_status = Some(status);
            (output, false, part.glob)
        } else if part.expand {
            (
                expand_vars_in_state(&part.text, state),
                part.expand,
                part.glob,
            )
        } else {
            (part.text.clone(), part.expand, part.glob)
        };

        if text.is_empty() {
            continue;
        }
        match parts.last_mut() {
            Some(last) if last.expand == expand && last.glob == glob => {
                last.text.push_str(&text);
            }
            _ => parts.push(WordPart::text(text, expand, glob)),
        }
    }

    let mut value: String = parts.iter().map(|part| part.text.as_str()).collect();
    if has_unquoted_tilde_prefix(arg)
        && let Some(first) = parts.first_mut()
        && let Some(expanded) = crate::engine::path::expand_tilde(&first.text)
    {
        first.text = expanded;
        value = parts.iter().map(|part| part.text.as_str()).collect();
    }
    Arg {
        value,
        quoted: arg.quoted,
        parts,
    }
}

/// Expand a command's prefix assignments (`VAR=value cmd ...`).
pub fn expanded_assignments(
    assignments: &[(String, Arg)],
    state: &mut ShellState,
) -> Vec<(String, String)> {
    assignments
        .iter()
        .map(|(key, value)| (key.clone(), expand_arg(value, state)))
        .collect()
}
