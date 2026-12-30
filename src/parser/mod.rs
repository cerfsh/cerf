mod ast;
mod combinators;
mod expand;

// Re-export the public surface so that `crate::parser::*` keeps working
// for all existing callers (engine.rs, main.rs, etc.).
pub use ast::{
    Arg, CommandEntry, CommandNode, Connector, Pipeline, Redirect, RedirectKind, SimpleCommand,
    WordPart,
};
pub use combinators::is_reserved_word;
pub use expand::{expand_vars_in_state, has_unquoted_tilde_prefix};

// ── Public API ────────────────────────────────────────────────────────────

pub fn join_continuations(input: &str) -> String {
    let mut result = String::new();
    let mut lines = input.lines().peekable();
    while let Some(line) = lines.next() {
        let mut current = line.to_string();
        while current.trim_end().ends_with(',') && lines.peek().is_some() {
            let trimmed = current.trim_end();
            current = trimmed[..trimmed.len() - 1].to_string();
            if let Some(next_line) = lines.next() {
                current.push_str(next_line);
            }
        }
        result.push_str(&current);
        result.push('\n');
    }
    if input.ends_with('\n') && !result.ends_with('\n') {
        result.push('\n');
    }
    result.trim_end_matches('\n').to_string()
}

/// Find the byte index of the `)` matching the `(` at `open`.
///
/// The scan understands nested parentheses, quotes, backslash escapes, and
/// comments, so `$(echo "$(date)")` and `$(echo ')')` close at the right
/// place. Returns `None` when the group is not closed.
pub(crate) fn matching_paren(input: &str, open: usize) -> Option<usize> {
    let bytes = input.as_bytes();
    if bytes.get(open) != Some(&b'(') {
        return None;
    }
    let mut depth = 0i32;
    let mut index = open;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut at_word_start = true;

    while index < bytes.len() {
        let byte = bytes[index];
        if escaped {
            escaped = false;
            index += 1;
            at_word_start = false;
            continue;
        }
        if in_single {
            if byte == b'\'' {
                in_single = false;
            }
            index += 1;
            continue;
        }
        if in_double {
            match byte {
                b'\\' => {
                    escaped = true;
                    index += 1;
                }
                b'"' => {
                    in_double = false;
                    index += 1;
                }
                b'$' if bytes.get(index + 1) == Some(&b'(') => {
                    let close = matching_paren(input, index + 1)?;
                    index = close + 1;
                }
                _ => index += 1,
            }
            continue;
        }

        match byte {
            b'\\' => {
                escaped = true;
                index += 1;
                at_word_start = false;
            }
            b'\'' => {
                in_single = true;
                index += 1;
                at_word_start = false;
            }
            b'"' => {
                in_double = true;
                index += 1;
                at_word_start = false;
            }
            b'#' if at_word_start => {
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                at_word_start = true;
            }
            b'(' => {
                depth += 1;
                index += 1;
                at_word_start = true;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
                index += 1;
                at_word_start = true;
            }
            b'\n' | b' ' | b'\t' | b'\r' | b';' | b'&' | b'|' => {
                at_word_start = true;
                index += 1;
            }
            _ => {
                at_word_start = false;
                index += 1;
            }
        }
    }

    None
}

/// True when an unquoted `$(` or a command-position `(` is still open.
fn has_unclosed_parenthesis(input: &str) -> bool {
    let bytes = input.as_bytes();
    let mut index = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    let mut at_word_start = true;

    while index < bytes.len() {
        let byte = bytes[index];
        if escaped {
            escaped = false;
            index += 1;
            at_word_start = false;
            continue;
        }
        if in_single {
            if byte == b'\'' {
                in_single = false;
            }
            index += 1;
            continue;
        }
        if in_double {
            match byte {
                b'\\' => {
                    escaped = true;
                    index += 1;
                }
                b'"' => {
                    in_double = false;
                    index += 1;
                }
                b'$' if bytes.get(index + 1) == Some(&b'(') => {
                    match matching_paren(input, index + 1) {
                        Some(close) => index = close + 1,
                        None => return true,
                    }
                }
                _ => index += 1,
            }
            continue;
        }

        match byte {
            b'\\' => {
                escaped = true;
                index += 1;
                at_word_start = false;
            }
            b'\'' => {
                in_single = true;
                index += 1;
                at_word_start = false;
            }
            b'"' => {
                in_double = true;
                index += 1;
                at_word_start = false;
            }
            b'#' if at_word_start => {
                while index < bytes.len() && bytes[index] != b'\n' {
                    index += 1;
                }
                at_word_start = true;
            }
            b'$' if bytes.get(index + 1) == Some(&b'(') => {
                match matching_paren(input, index + 1) {
                    Some(close) => index = close + 1,
                    None => return true,
                }
                at_word_start = false;
            }
            b'(' if at_word_start => {
                match matching_paren(input, index) {
                    Some(close) => index = close + 1,
                    None => return true,
                }
                at_word_start = false;
            }
            b'\n' | b' ' | b'\t' | b'\r' | b';' | b'&' | b'|' => {
                at_word_start = true;
                index += 1;
            }
            _ => {
                at_word_start = false;
                index += 1;
            }
        }
    }

    false
}

/// Check whether the input looks incomplete and the shell should keep
/// reading more lines before attempting to parse.
///
/// This is a lightweight heuristic (no full parse) that catches the most
/// common multi-line patterns:
/// - Unbalanced `{` / `}` braces (control-flow blocks)
/// - A trailing connector / pipe (`|`, `&&`, `||`)
/// - A trailing comma (Cerf's explicit line-continuation character)
pub fn is_incomplete(input: &str) -> bool {
    let joined = join_continuations(input);
    let s = joined.trim();
    if s.is_empty() {
        return false;
    }

    // 1. Trailing comma → explicit continuation.
    if s.ends_with(',') {
        return true;
    }

    // 2. Trailing connector / pipe → next line has the RHS.
    if s.ends_with('|') || s.ends_with("&&") || s.ends_with("||") {
        return true;
    }

    // 3. An open subshell or command substitution needs the rest of its body.
    if has_unclosed_parenthesis(s) {
        return true;
    }

    // 4. Unbalanced braces (skip characters inside quotes). A `#` only starts
    // a comment at a word boundary, so `a#b` keeps its literal `#`.
    let mut depth: i32 = 0;
    let mut chars = s.chars().peekable();
    let mut at_word_start = true;
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                for c in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                }
                at_word_start = false;
            }
            '\'' => {
                for c in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                }
                at_word_start = false;
            }
            '#' if at_word_start => {
                // Skip the line comment; the next line starts a new word.
                for c in chars.by_ref() {
                    if c == '\n' {
                        break;
                    }
                }
                at_word_start = true;
            }
            '$' if chars.peek() == Some(&'{') => {
                // Parameter expansion braces are not control-flow blocks.
                // Consume through the closing brace (or newline) so an
                // unterminated `${` reaches the parser as a bad substitution
                // instead of looking like an open block.
                chars.next();
                for c in chars.by_ref() {
                    if c == '}' || c == '\n' {
                        break;
                    }
                }
                at_word_start = false;
            }
            '{' => {
                depth += 1;
                at_word_start = true;
            }
            '}' => {
                depth -= 1;
                at_word_start = true;
            }
            '\n' | ' ' | '\t' | '\r' | ';' | '&' | '|' | '(' | ')' => {
                at_word_start = true;
            }
            _ => at_word_start = false,
        }
    }
    depth > 0
}

/// Verify that every active `${` (outside single quotes) has a closing `}`.
///
/// Expansion happens at execution time, so without this check the parser would
/// accept `echo ${HOME` and the expander would silently consume the rest of
/// the line. Report it as a syntax error instead.
fn validate_braced_expansions(input: &str) -> Result<(), String> {
    let mut chars = input.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    while let Some(ch) = chars.next() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' if !in_single => escaped = true,
            '\'' if !in_double => in_single = !in_single,
            '"' if !in_single => in_double = !in_double,
            '$' if !in_single && chars.peek() == Some(&'{') => {
                chars.next();
                let mut closed = false;
                for next in chars.by_ref() {
                    if next == '}' {
                        closed = true;
                        break;
                    }
                    if next == '\n' {
                        break;
                    }
                }
                if !closed {
                    return Err("bad substitution: missing '}'".to_string());
                }
            }
            _ => {}
        }
    }

    Ok(())
}

/// Reject syntax this shell deliberately does not implement.
///
/// Backticks and arithmetic expansion are checked before parsing so they fail
/// with a clear diagnostic instead of being misread as literal text or a
/// nested subshell.
fn validate_unsupported_syntax(input: &str) -> Result<(), String> {
    let bytes = input.as_bytes();
    let mut index = 0;
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;

    while index < bytes.len() {
        let byte = bytes[index];
        if escaped {
            escaped = false;
            index += 1;
            continue;
        }
        if in_single {
            if byte == b'\'' {
                in_single = false;
            }
            index += 1;
            continue;
        }
        if in_double {
            match byte {
                b'\\' => {
                    escaped = true;
                    index += 1;
                }
                b'"' => {
                    in_double = false;
                    index += 1;
                }
                b'`' => {
                    return Err(
                        "backtick command substitution is not supported; use $(...)".to_string()
                    );
                }
                b'$' if bytes.get(index + 1) == Some(&b'(') => {
                    if bytes.get(index + 2) == Some(&b'(') {
                        return Err("arithmetic expansion is not supported".to_string());
                    }
                    // A substitution body is a fresh shell context: quotes
                    // inside it protect syntax even when the `$(` itself is
                    // inside a double-quoted word.
                    if let Some(close) = matching_paren(input, index + 1) {
                        validate_unsupported_syntax(&input[index + 2..close])?;
                        index = close + 1;
                    } else {
                        index += 1;
                    }
                }
                _ => index += 1,
            }
            continue;
        }

        match byte {
            b'\\' => {
                escaped = true;
                index += 1;
            }
            b'\'' => {
                in_single = true;
                index += 1;
            }
            b'"' => {
                in_double = true;
                index += 1;
            }
            b'`' => {
                return Err(
                    "backtick command substitution is not supported; use $(...)".to_string()
                );
            }
            b'$' if bytes.get(index + 1) == Some(&b'(') => {
                if bytes.get(index + 2) == Some(&b'(') {
                    return Err("arithmetic expansion is not supported".to_string());
                }
                if let Some(close) = matching_paren(input, index + 1) {
                    validate_unsupported_syntax(&input[index + 2..close])?;
                    index = close + 1;
                } else {
                    index += 1;
                }
            }
            _ => index += 1,
        }
    }

    Ok(())
}

/// True when every line is blank or a `#` comment. Used to distinguish
/// comment-only input from a real parse failure.
/// Remove unquoted comments from shell input, keeping newlines so a trailing
/// comment does not join the next command line.
///
/// A `#` starts a comment only at the beginning of a word (start of input or
/// after whitespace / a control operator), matching POSIX. A `#` inside a word
/// (`foo#bar`) or inside quotes stays literal.
/// True when the word ending just before horizontal whitespace is an
/// if/elif/while condition keyword at command position, so a following `!`
/// negates the condition's pipeline. The keyword must start a token, and a
/// preceding closer only counts when it closed syntax rather than sitting
/// literal mid-word.
fn condition_keyword_before(
    out: &str,
    close_syntax: bool,
    open_syntax: bool,
    paren_open_syntax: bool,
) -> bool {
    let bytes = out.as_bytes();
    let mut i = bytes.len();
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t' | b'\r') {
        i -= 1;
    }
    let end = i;
    while i > 0 && (bytes[i - 1].is_ascii_alphanumeric() || bytes[i - 1] == b'_') {
        i -= 1;
    }
    let word = &out[i..end];
    if !matches!(word, "if" | "elif" | "while") {
        return false;
    }
    while i > 0 && matches!(bytes[i - 1], b' ' | b'\t' | b'\r') {
        i -= 1;
    }
    if i == 0 {
        return true;
    }
    let predecessor = bytes[i - 1];
    match predecessor {
        b';' | b'&' | b'|' | b'\n' => true,
        b'{' => open_syntax,
        b'(' => paren_open_syntax,
        b')' | b'}' => close_syntax,
        _ => false,
    }
}

fn strip_comments(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    let mut in_single = false;
    let mut in_double = false;
    let mut escaped = false;
    // True until a non-delimiter character is emitted; comments may only
    // start at a word boundary.
    let mut at_word_start = true;
    // Paren frames: (dollar_open, syntax) — true syntax when the open paren
    // is command syntax rather than a literal word character.
    let mut paren_frames: Vec<(bool, bool)> = Vec::new();
    // Brace frames: (dollar_open, word_flag_at_open).
    let mut brace_frames: Vec<(bool, bool)> = Vec::new();
    // True right after a command separator, where `(` opens a subshell.
    let mut after_separator = true;
    // True when the previous emitted character was part of a word, so the
    // keyword lookup runs once on the word-to-whitespace transition.
    let mut last_word_char = false;
    // True when the most recent unquoted close was syntax, so a spaced
    // closer before a condition keyword still marks command position.
    let mut close_syntax = false;
    // True when the most recent unquoted `{` opened syntax (a block body).
    let mut open_syntax = false;
    // True when the most recent unquoted `(` opened a command subshell.
    let mut paren_open_syntax = false;

    while let Some(ch) = chars.next() {
        if escaped {
            out.push(ch);
            escaped = false;
            at_word_start = false;
            after_separator = false;
            continue;
        }

        if !in_single && ch == '$' {
            if chars.peek() == Some(&'{') {
                brace_frames.push((true, false));
                out.push('$');
                out.push('{');
                chars.next();
                at_word_start = false;
                after_separator = false;
                continue;
            }
            if chars.peek() == Some(&'(') {
                paren_frames.push((true, true));
                out.push('$');
                out.push('(');
                chars.next();
                // The substitution body is a fresh command list: comments
                // and subshells inside it start at a word/command start.
                at_word_start = true;
                after_separator = true;
                paren_open_syntax = true;
                continue;
            }
        }

        match ch {
            '\\' if !in_single => {
                out.push(ch);
                escaped = true;
            }
            '\'' if !in_double => {
                in_single = !in_single;
                out.push(ch);
                at_word_start = false;
                after_separator = false;
            }
            '"' if !in_single => {
                in_double = !in_double;
                out.push(ch);
                at_word_start = false;
                after_separator = false;
            }
            '#' if !in_single && !in_double && at_word_start => {
                // Drop the comment through the end of the line, but keep the
                // newline itself so command separation is unchanged.
                for next in chars.by_ref() {
                    if next == '\n' {
                        out.push('\n');
                        break;
                    }
                }
                at_word_start = true;
                after_separator = true;
            }
            '\n' => {
                out.push(ch);
                at_word_start = true;
                after_separator = true;
            }
            ' ' | '\t' | '\r' | ';' | '&' | '|' => {
                out.push(ch);
                at_word_start = true;
                let from_word = last_word_char;
                last_word_char = false;
                after_separator = if matches!(ch, ';' | '&' | '|') {
                    true
                } else if from_word {
                    after_separator
                        || condition_keyword_before(
                            &out,
                            close_syntax,
                            open_syntax,
                            paren_open_syntax,
                        )
                } else {
                    after_separator
                };
            }
            '(' => {
                out.push(ch);
                if in_single || in_double {
                    // Quoted parens are literal word characters.
                    at_word_start = false;
                    after_separator = false;
                    paren_open_syntax = false;
                } else {
                    let syntax = after_separator && at_word_start;
                    paren_frames.push((false, syntax));
                    at_word_start = true;
                    // A command subshell body starts a fresh command list.
                    after_separator = syntax;
                    paren_open_syntax = syntax;
                }
            }
            ')' => {
                out.push(ch);
                let top_dollar = paren_frames.last().is_some_and(|(dollar, _)| *dollar);
                if (in_single || in_double) && !top_dollar {
                    at_word_start = false;
                    after_separator = false;
                    close_syntax = false;
                } else if let Some((dollar, syntax)) = paren_frames.pop() {
                    // A substitution close continues the outer word; a plain
                    // group restores whether its open was command syntax.
                    at_word_start = if dollar { false } else { syntax };
                    after_separator = false;
                    close_syntax = !dollar && syntax;
                } else {
                    after_separator = false;
                    close_syntax = false;
                }
            }
            '{' => {
                out.push(ch);
                if in_single || in_double {
                    at_word_start = false;
                    after_separator = false;
                    open_syntax = false;
                } else {
                    let word_flag = at_word_start;
                    brace_frames.push((false, word_flag));
                    at_word_start = true;
                    // A block body starts a fresh command list.
                    after_separator = word_flag;
                    open_syntax = word_flag;
                }
            }
            '}' => {
                out.push(ch);
                let top_dollar = brace_frames.last().is_some_and(|(dollar, _)| *dollar);
                if (in_single || in_double) && !top_dollar {
                    at_word_start = false;
                    after_separator = false;
                    close_syntax = false;
                    open_syntax = false;
                } else if let Some((dollar, word_flag)) = brace_frames.pop() {
                    at_word_start = if dollar { false } else { word_flag };
                    after_separator = false;
                    close_syntax = !dollar && word_flag;
                    open_syntax = false;
                } else {
                    after_separator = false;
                    close_syntax = false;
                    open_syntax = false;
                }
            }
            '!' if at_word_start && !in_single && !in_double => {
                out.push(ch);
                at_word_start = false;
                // Only a `!` at command position is pipeline negation;
                // ordinary arguments keep the separator state unchanged so
                // they do not flip how a following `(` is classified. A
                // condition-leading keyword (if/elif/while) is command
                // position even though its word cleared the separator.
                if !after_separator
                    && condition_keyword_before(&out, close_syntax, open_syntax, paren_open_syntax)
                {
                    after_separator = true;
                }
            }
            _ => {
                out.push(ch);
                at_word_start = false;
                after_separator = false;
                last_word_char = true;
            }
        }
    }

    out
}

pub fn is_blank_or_comment_only(input: &str) -> bool {
    input
        .lines()
        .all(|line| line.trim().is_empty() || line.trim_start().starts_with('#'))
}

/// Drop leading blank and comment-only lines, leaving the first line that
/// should be parsed.
fn skip_leading_comments(input: &str) -> &str {
    let mut rest = input;
    loop {
        let line_end = rest.find('\n').map_or(rest.len(), |i| i + 1);
        let line = rest[..line_end].trim();
        if !line.is_empty() && !line.starts_with('#') {
            return rest;
        }
        if line_end == rest.len() {
            return "";
        }
        rest = &rest[line_end..];
    }
}

/// Parse an entire input line without writing diagnostics.
///
/// Returns `Ok(None)` when the input is empty or comment-only and `Ok(Some)`
/// with at least one entry otherwise. `Err` carries the diagnostic text that
/// [`parse_input`] prints.
pub(crate) fn parse_input_quiet(input: &str) -> Result<Option<Vec<CommandEntry>>, String> {
    let preprocessed = join_continuations(&strip_comments(input));
    let s = skip_leading_comments(&preprocessed).trim();
    if s.is_empty() {
        return Ok(None);
    }

    validate_braced_expansions(s)?;
    validate_unsupported_syntax(s)?;

    match combinators::parse_command_list(s) {
        Ok((rem, entries)) => {
            if !rem.trim().is_empty() {
                return Err(format!("near unexpected token '{}'", rem.trim()));
            }
            if entries.is_empty() {
                Ok(None)
            } else {
                Ok(Some(entries))
            }
        }
        Err(_) => Err("incomplete or invalid command".to_string()),
    }
}

/// Parse an entire input line into a list of [`CommandEntry`] items.
///
/// Returns `None` if the line is empty or a comment.
/// Returns `Some(entries)` where `entries` has at least one element.
///
/// Variable expansion is deliberately *not* performed here: the AST keeps
/// `$name` references so bodies run with current values, and so variable
/// contents are never re-parsed as syntax. `shell_vars` is accepted for
/// API compatibility and ignored.
pub fn parse_input(
    input: &str,
    _shell_vars: &std::collections::HashMap<String, crate::engine::state::Variable>,
) -> Option<Vec<CommandEntry>> {
    match parse_input_quiet(input) {
        Ok(entries) => entries,
        Err(message) => {
            eprintln!("cerf: syntax error: {}", message);
            None
        }
    }
}

/// Backwards-compatible alias — kept so call-sites in main.rs don't break.
pub fn parse_pipeline(
    input: &str,
    shell_vars: &std::collections::HashMap<String, crate::engine::state::Variable>,
) -> Option<Vec<CommandEntry>> {
    parse_input(input, shell_vars)
}

#[cfg(test)]
pub fn parse_line(input: &str) -> Option<CommandNode> {
    parse_line_with_vars(input, &std::collections::HashMap::new())
}

#[cfg(test)]
pub fn parse_line_with_vars(
    input: &str,
    vars: &std::collections::HashMap<String, crate::engine::state::Variable>,
) -> Option<CommandNode> {
    parse_input(input, vars).and_then(|mut v| {
        if v.len() == 1 && v[0].pipeline.commands.len() == 1 {
            Some(v.remove(0).pipeline.commands.remove(0))
        } else {
            None
        }
    })
}

// ── Tests ──────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::ast::arg_values;

    // ── single-command tests ───────────────────────────────────────────────

    #[test]
    fn test_parse_simple() {
        let cmd = parse_line("ls -la").unwrap();
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("ls"));
        assert_eq!(arg_values(cmd.args()), vec!["-la"]);
    }

    #[test]
    fn test_parse_quoted() {
        let cmd = parse_line("echo \"hello world\"").unwrap();
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("echo"));
        assert_eq!(arg_values(cmd.args()), vec!["hello world"]);
    }

    #[test]
    fn test_parse_mixed() {
        let cmd = parse_line("cd \"My Documents\" backup").unwrap();
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("cd"));
        assert_eq!(arg_values(cmd.args()), vec!["My Documents", "backup"]);
    }

    #[test]
    fn test_extra_spaces() {
        let cmd = parse_line("  ls   -la  ").unwrap();
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("ls"));
        assert_eq!(arg_values(cmd.args()), vec!["-la"]);
    }

    #[test]
    fn test_empty() {
        assert!(parse_line("").is_none());
        assert!(parse_line("   ").is_none());
    }

    #[test]
    fn test_comment() {
        assert!(parse_line("# comment").is_none());
        assert!(parse_line("   # comment indented").is_none());
        assert!(is_blank_or_comment_only("# one\n   # two\n"));
        assert!(!is_blank_or_comment_only("# comment\necho hi"));
    }

    #[test]
    fn test_unterminated_braced_variable_is_a_syntax_error() {
        let vars = std::collections::HashMap::new();
        assert!(parse_pipeline("echo ${HOME", &vars).is_none());
        assert!(parse_pipeline("echo ${HOME; /bin/echo tail", &vars).is_none());
        // Quoted or escaped `${` stays literal data and is not an error.
        assert!(parse_pipeline("echo '${HOME'", &vars).is_some());
        assert!(parse_pipeline("echo \\${HOME", &vars).is_some());
    }

    #[test]
    fn test_leading_comment_lines_are_skipped() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("# leading\n\necho hi", &vars).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(
            entries[0].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("echo")
        );
    }

    // ── connector / pipeline tests ────────────────────────────────────────

    #[test]
    fn test_newline_separator() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("echo hello\necho world", &vars).unwrap();
        // If newlines are separators, we should have 2 entries.
        // If they are just whitespace, we'll have 1 entry with 3 args.
        assert_eq!(entries.len(), 2, "Newline should be a command separator");
    }

    #[test]
    fn test_semicolon_two_commands() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("echo hello ; echo world", &vars).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].connector, None);
        assert_eq!(
            entries[0].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("echo")
        );
        assert_eq!(entries[1].connector, Some(Connector::Semi));
        assert_eq!(
            entries[1].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("echo")
        );
    }

    #[test]
    fn test_and_operator() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("make && make install", &vars).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].connector, None);
        assert_eq!(
            entries[0].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("make")
        );
        assert_eq!(entries[1].connector, Some(Connector::And));
        assert_eq!(
            entries[1].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("make")
        );
        assert_eq!(
            arg_values(entries[1].pipeline.commands[0].args()),
            vec!["install"]
        );
    }

    #[test]
    fn test_or_operator() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("cat file.txt || echo missing", &vars).unwrap();
        assert_eq!(entries.len(), 2);
        assert_eq!(
            entries[0].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("cat")
        );
        assert_eq!(entries[1].connector, Some(Connector::Or));
        assert_eq!(
            entries[1].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("echo")
        );
        assert_eq!(
            arg_values(entries[1].pipeline.commands[0].args()),
            vec!["missing"]
        );
    }

    #[test]
    fn test_chained_operators() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("a && b || c ; d", &vars).unwrap();
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[1].connector, Some(Connector::And));
        assert_eq!(entries[2].connector, Some(Connector::Or));
        assert_eq!(entries[3].connector, Some(Connector::Semi));
    }

    // ── piping tests ──────────────────────────────────────────────────────

    #[test]
    fn test_single_pipe() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("ls | grep foo", &vars).unwrap();
        assert_eq!(entries.len(), 1);
        let pipeline = &entries[0].pipeline;
        assert_eq!(pipeline.commands.len(), 2);
        assert_eq!(pipeline.commands[0].name().map(|n| n.as_str()), Some("ls"));
        assert_eq!(
            pipeline.commands[1].name().map(|n| n.as_str()),
            Some("grep")
        );
        assert_eq!(arg_values(pipeline.commands[1].args()), vec!["foo"]);
    }

    #[test]
    fn test_multi_pipe() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("cat f | sort | uniq", &vars).unwrap();
        assert_eq!(entries.len(), 1);
        let pipeline = &entries[0].pipeline;
        assert_eq!(pipeline.commands.len(), 3);
        assert_eq!(pipeline.commands[0].name().map(|n| n.as_str()), Some("cat"));
        assert_eq!(
            pipeline.commands[1].name().map(|n| n.as_str()),
            Some("sort")
        );
        assert_eq!(
            pipeline.commands[2].name().map(|n| n.as_str()),
            Some("uniq")
        );
    }

    #[test]
    fn test_not_operator() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("! ls", &vars).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].pipeline.negated);
        assert_eq!(
            entries[0].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("ls")
        );

        let entries = parse_pipeline("!  ls -la", &vars).unwrap();
        assert_eq!(
            entries[0].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("ls")
        );
        assert!(entries[0].pipeline.negated);
    }

    #[test]
    fn test_not_with_pipe() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("! ls | grep foo", &vars).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].pipeline.negated);
        assert_eq!(entries[0].pipeline.commands.len(), 2);
    }

    #[test]
    fn test_pipe_with_connectors() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("ls | grep foo && echo done", &vars).unwrap();
        assert_eq!(entries.len(), 2);
        // First entry is a pipeline: ls | grep foo
        assert_eq!(entries[0].pipeline.commands.len(), 2);
        assert_eq!(
            entries[0].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("ls")
        );
        assert_eq!(
            entries[0].pipeline.commands[1].name().map(|n| n.as_str()),
            Some("grep")
        );
        // Second entry is a simple command: echo done
        assert_eq!(entries[1].connector, Some(Connector::And));
        assert_eq!(entries[1].pipeline.commands.len(), 1);
        assert_eq!(
            entries[1].pipeline.commands[0].name().map(|n| n.as_str()),
            Some("echo")
        );
    }

    // ── redirection tests ─────────────────────────────────────────────────

    #[test]
    fn test_redirect_stdout() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("echo hi > out.txt", &vars).unwrap();
        let cmd = &entries[0].pipeline.commands[0];
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("echo"));
        assert_eq!(arg_values(cmd.args()), vec!["hi"]);
        assert_eq!(cmd.redirects().len(), 1);
        assert_eq!(cmd.redirects()[0].kind, RedirectKind::StdoutOverwrite);
        assert_eq!(cmd.redirects()[0].file.value, "out.txt");
    }

    #[test]
    fn test_redirect_append() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("echo hi >> out.txt", &vars).unwrap();
        let cmd = &entries[0].pipeline.commands[0];
        assert_eq!(cmd.redirects().len(), 1);
        assert_eq!(cmd.redirects()[0].kind, RedirectKind::StdoutAppend);
        assert_eq!(cmd.redirects()[0].file.value, "out.txt");
    }

    #[test]
    fn test_redirect_stderr_and_fd_duplication() {
        let cmd = parse_line("echo hi 2>err.txt 2>&1").unwrap();
        let redirects = cmd.redirects();
        assert_eq!(redirects.len(), 2);
        assert_eq!(redirects[0].fd, 2);
        assert_eq!(redirects[0].kind, RedirectKind::StdoutOverwrite);
        assert_eq!(redirects[0].file.value, "err.txt");
        assert_eq!(redirects[1].fd, 2);
        assert_eq!(redirects[1].kind, RedirectKind::FdDup);
        assert_eq!(redirects[1].file.value, "1");

        // A space between the number and `>` keeps the number as an argument.
        let cmd = parse_line("echo 2 >out.txt").unwrap();
        assert_eq!(arg_values(cmd.args()), vec!["2"]);
        assert_eq!(cmd.redirects()[0].fd, 1);
    }

    #[test]
    fn test_redirect_stdin() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("sort < in.txt", &vars).unwrap();
        let cmd = &entries[0].pipeline.commands[0];
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("sort"));
        assert_eq!(cmd.redirects().len(), 1);
        assert_eq!(cmd.redirects()[0].kind, RedirectKind::StdinFrom);
        assert_eq!(cmd.redirects()[0].file.value, "in.txt");
    }

    #[test]
    fn test_pipe_with_redirect() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("cat < in.txt | sort > out.txt", &vars).unwrap();
        let pipeline = &entries[0].pipeline;
        assert_eq!(pipeline.commands.len(), 2);
        // First command: cat < in.txt
        assert_eq!(pipeline.commands[0].name().map(|n| n.as_str()), Some("cat"));
        assert_eq!(pipeline.commands[0].redirects().len(), 1);
        assert_eq!(
            pipeline.commands[0].redirects()[0].kind,
            RedirectKind::StdinFrom
        );
        // Last command: sort > out.txt
        assert_eq!(
            pipeline.commands[1].name().map(|n| n.as_str()),
            Some("sort")
        );
        assert_eq!(pipeline.commands[1].redirects().len(), 1);
        assert_eq!(
            pipeline.commands[1].redirects()[0].kind,
            RedirectKind::StdoutOverwrite
        );
    }

    // ── integration: parsing defers expansion to execution ───────────────

    #[test]
    fn test_parse_line_keeps_var_reference_in_arg() {
        let mut vars = std::collections::HashMap::new();
        vars.insert(
            "CERF_DIR".to_string(),
            crate::engine::state::Variable::new_string("/tmp/test".to_string()),
        );
        let cmd = parse_line_with_vars("cd $CERF_DIR", &vars).unwrap();
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("cd"));
        assert_eq!(arg_values(cmd.args()), vec!["$CERF_DIR"]);
    }

    #[test]
    fn test_parse_line_keeps_var_reference_in_quoted_arg() {
        let mut vars = std::collections::HashMap::new();
        vars.insert(
            "CERF_MSG".to_string(),
            crate::engine::state::Variable::new_string("hello world".to_string()),
        );
        let cmd = parse_line_with_vars("echo \"$CERF_MSG\"", &vars).unwrap();
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("echo"));
        assert_eq!(arg_values(cmd.args()), vec!["$CERF_MSG"]);
    }

    #[test]
    fn test_parse_line_expands_path_var() {
        let mut vars = std::collections::HashMap::new();
        vars.insert(
            "PATH".to_string(),
            crate::engine::state::Variable::new_string("some_path".to_string()),
        );
        let expanded = expand::expand_vars("echo $PATH", &vars);
        assert!(
            expanded.contains("some_path"),
            "expanded line should contain the PATH value"
        );
    }

    #[test]
    fn test_parse_empty_quoted_words() {
        let cmd = parse_line("echo \"\" ''").unwrap();
        assert_eq!(arg_values(cmd.args()), vec!["", ""]);
        assert!(cmd.args().iter().all(|a| a.quoted));
    }

    // ── shell variable tests ──────────────────────────────────────────────

    #[test]
    fn test_parse_assignment_only() {
        let cmd = parse_line("FOO=bar").unwrap();
        assert!(cmd.name().is_none());
        assert_eq!(cmd.assignments()[0].0, "FOO");
        assert_eq!(cmd.assignments()[0].1.value, "bar");
    }

    #[test]
    fn test_parse_multiple_assignments() {
        let cmd = parse_line("A=1 B=2 C=3").unwrap();
        assert_eq!(cmd.assignments().len(), 3);
        assert_eq!(cmd.assignments()[0].0, "A");
        assert_eq!(cmd.assignments()[0].1.value, "1");
        assert_eq!(cmd.assignments()[2].0, "C");
        assert_eq!(cmd.assignments()[2].1.value, "3");
    }

    #[test]
    fn test_parse_assignment_with_command() {
        let cmd = parse_line("VAR=val ls -l").unwrap();
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("ls"));
        assert_eq!(cmd.assignments()[0].0, "VAR");
        assert_eq!(cmd.assignments()[0].1.value, "val");
        assert_eq!(arg_values(cmd.args()), vec!["-l"]);
    }

    #[test]
    fn test_parse_assignment_quoted_value() {
        let cmd = parse_line("MSG=\"hello world\" echo").unwrap();
        assert_eq!(cmd.assignments()[0].0, "MSG");
        assert_eq!(cmd.assignments()[0].1.value, "hello world");
        assert_eq!(cmd.name().map(|n| n.as_str()), Some("echo"));
    }

    // ── control flow tests ──────────────────────────────────────────────────

    #[test]
    fn test_parse_if_simple() {
        let cmd = parse_line("if true { echo ok }").unwrap();
        match cmd {
            CommandNode::If {
                branches,
                else_branch,
                ..
            } => {
                assert_eq!(branches.len(), 1);
                assert!(else_branch.is_none());
            }
            _ => panic!("Expected If node"),
        }
    }

    #[test]
    fn test_parse_if_elif_else() {
        let cmd = parse_line("if cmd1 { echo 1 } elif cmd2 { echo 2 } else { echo 3 }").unwrap();
        match cmd {
            CommandNode::If {
                branches,
                else_branch,
                ..
            } => {
                assert_eq!(branches.len(), 2);
                assert!(else_branch.is_some());
            }
            _ => panic!("Expected If node"),
        }
    }

    #[test]
    fn test_parse_func() {
        let cmd = parse_line("func my_func { echo ok }").unwrap();
        match cmd {
            CommandNode::FuncDecl { name, body } => {
                assert_eq!(name, "my_func");
                assert_eq!(body.len(), 1);
            }
            _ => panic!("Expected FuncDecl node"),
        }
    }

    #[test]
    fn test_parse_for_loop() {
        let cmd = parse_line("for x in a b c { echo $x }").unwrap();
        match cmd {
            CommandNode::For {
                var, items, body, ..
            } => {
                assert_eq!(var, "x");
                assert_eq!(arg_values(&items), vec!["a", "b", "c"]);
                assert_eq!(body.len(), 1);
            }
            _ => panic!("Expected For node"),
        }
    }

    #[test]
    fn test_parse_while_loop() {
        let cmd = parse_line("while true { echo ok }").unwrap();
        match cmd {
            CommandNode::While { cond, body, .. } => {
                assert_eq!(cond.len(), 1);
                assert_eq!(body.len(), 1);
            }
            _ => panic!("Expected While node"),
        }
    }

    #[test]
    fn test_parse_loop() {
        let cmd = parse_line("loop { echo ok }").unwrap();
        match cmd {
            CommandNode::Loop { body, .. } => {
                assert_eq!(body.len(), 1);
            }
            _ => panic!("Expected Loop node"),
        }
    }

    #[test]
    fn test_parse_subshell() {
        let cmd = parse_line("(echo ok)").unwrap();
        match cmd {
            CommandNode::Subshell { body, .. } => {
                assert_eq!(body.len(), 1);
                assert_eq!(
                    body[0].pipeline.commands[0].name().map(|n| n.as_str()),
                    Some("echo")
                );
            }
            _ => panic!("Expected Subshell node"),
        }

        let cmd = parse_line("( (echo nested) )").unwrap();
        match cmd {
            CommandNode::Subshell { body, .. } => match &body[0].pipeline.commands[0] {
                CommandNode::Subshell { body, .. } => assert_eq!(body.len(), 1),
                _ => panic!("Expected nested Subshell"),
            },
            _ => panic!("Expected Subshell node"),
        }
    }

    #[test]
    fn test_parse_subshell_redirects_and_pipelines() {
        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("(echo hi) > out.txt", &vars).unwrap();
        match &entries[0].pipeline.commands[0] {
            CommandNode::Subshell { redirects, .. } => {
                assert_eq!(redirects.len(), 1);
                assert_eq!(redirects[0].file.value, "out.txt");
            }
            _ => panic!("Expected Subshell node"),
        }

        let entries = parse_pipeline("(echo hi) | cat", &vars).unwrap();
        assert_eq!(entries[0].pipeline.commands.len(), 2);
        assert!(matches!(
            entries[0].pipeline.commands[0],
            CommandNode::Subshell { .. }
        ));

        let entries = parse_pipeline("echo hi | (str.trim)", &vars).unwrap();
        assert_eq!(entries[0].pipeline.commands.len(), 2);
        assert!(matches!(
            entries[0].pipeline.commands[1],
            CommandNode::Subshell { .. }
        ));

        let entries = parse_pipeline("! (test.false)", &vars).unwrap();
        assert!(entries[0].pipeline.negated);
        assert!(matches!(
            entries[0].pipeline.commands[0],
            CommandNode::Subshell { .. }
        ));
    }

    #[test]
    fn parentheses_are_literal_inside_words() {
        let cmd = parse_line("echo foo(bar)").unwrap();
        assert_eq!(arg_values(cmd.args()), vec!["foo(bar)"]);

        let vars = std::collections::HashMap::new();
        assert!(parse_pipeline("(echo hi", &vars).is_none());
    }

    #[test]
    fn incomplete_detection_understands_subshells() {
        assert!(is_incomplete("("));
        assert!(is_incomplete("(echo hi"));
        assert!(is_incomplete("(echo (nested)"));
        assert!(!is_incomplete("(echo hi)"));
        assert!(!is_incomplete("echo foo(bar)"));
    }

    #[test]
    fn test_join_continuations() {
        let input = "echo hello ,\nworld";
        let joined = join_continuations(input);
        assert_eq!(joined, "echo hello world");

        let input = "ls ,\n  -l ,\n  /tmp";
        let joined = join_continuations(input);
        assert_eq!(joined, "ls   -l   /tmp");
    }

    // ── is_incomplete tests ───────────────────────────────────────────────

    #[test]
    fn test_incomplete_unbalanced_brace() {
        assert!(is_incomplete("if true {"));
        assert!(is_incomplete("if true {\n  echo ok"));
        assert!(!is_incomplete("if true { echo ok }"));
    }

    #[test]
    fn test_incomplete_trailing_pipe() {
        assert!(is_incomplete("ls |"));
        assert!(is_incomplete("echo hello &&"));
        assert!(is_incomplete("echo hello ||"));
        assert!(!is_incomplete("ls | grep foo"));
    }

    #[test]
    fn test_incomplete_trailing_comma() {
        assert!(is_incomplete("echo hello,"));
        assert!(!is_incomplete("echo hello"));
    }

    #[test]
    fn test_incomplete_ignores_hash_inside_word() {
        assert!(!is_incomplete("if test.true { io.echo a#b }"));
        assert!(!is_incomplete("io.echo a#b"));
        // A `#` at a word boundary still starts a comment.
        assert!(is_incomplete("if test.true { # start of block"));
        assert!(!is_incomplete("if test.true { io.echo hi # comment\n}"));
    }

    #[test]
    fn test_incomplete_does_not_treat_parameter_braces_as_a_block() {
        assert!(!is_incomplete("io.echo ${HOME"));
        assert!(!is_incomplete("io.echo ${HOME}"));
        assert!(!is_incomplete("if true { io.echo ${HOME} }"));
        assert!(is_incomplete("if true { io.echo ${HOME"));
    }

    #[test]
    fn test_complete_multiline_if() {
        assert!(!is_incomplete("if true {\n  echo ok\n}"));
    }

    #[test]
    fn test_complete_simple() {
        assert!(!is_incomplete("echo hello"));
        assert!(!is_incomplete(""));
        assert!(!is_incomplete("   "));
    }

    // ── multi-line parse tests ────────────────────────────────────────────

    #[test]
    fn test_parse_multiline_if() {
        let vars = std::collections::HashMap::new();
        let input = "if true {\n  echo ok\n}";
        let entries = parse_pipeline(input, &vars).unwrap();
        assert_eq!(entries.len(), 1);
        match &entries[0].pipeline.commands[0] {
            CommandNode::If { branches, .. } => {
                assert_eq!(branches.len(), 1);
            }
            _ => panic!("Expected If node"),
        }
    }

    #[test]
    fn test_parse_multiline_for() {
        let vars = std::collections::HashMap::new();
        let input = "for x in a b c {\n  echo $x\n}";
        let entries = parse_pipeline(input, &vars).unwrap();
        assert_eq!(entries.len(), 1);
        match &entries[0].pipeline.commands[0] {
            CommandNode::For {
                var, items, body, ..
            } => {
                assert_eq!(var, "x");
                assert_eq!(arg_values(items), vec!["a", "b", "c"]);
                assert_eq!(body.len(), 1);
            }
            _ => panic!("Expected For node"),
        }
    }

    #[test]
    fn test_parse_multiline_commands() {
        let vars = std::collections::HashMap::new();
        let input = "echo hello\necho world";
        let entries = parse_pipeline(input, &vars).unwrap();
        assert_eq!(entries.len(), 2);
    }

    #[test]
    fn parses_command_substitution_in_arguments_and_assignments() {
        let cmd = parse_line("echo $(echo hi)").unwrap();
        let arg = &cmd.args()[0];
        let part = arg.parts.first().expect("word part");
        let body = part.command.as_ref().expect("substitution body");
        assert_eq!(
            body[0].pipeline.commands[0]
                .name()
                .map(|name| name.as_str()),
            Some("echo")
        );
        assert_eq!(arg_values(body[0].pipeline.commands[0].args()), vec!["hi"]);

        let cmd = parse_line("echo \"a$(echo b)c\"").unwrap();
        let parts = &cmd.args()[0].parts;
        assert_eq!(parts.len(), 3);
        assert_eq!(parts[0].text, "a");
        assert!(parts[1].command.is_some());
        assert_eq!(parts[2].text, "c");
        assert!(parts.iter().take(2).all(|part| !part.glob));
        assert!(parts[1].command.is_some());

        let cmd = parse_line("X=$(echo value)").unwrap();
        assert!(cmd.assignments()[0].1.parts[0].command.is_some());
    }

    #[test]
    fn parses_command_substitution_in_names_and_redirects() {
        let cmd = parse_line("$(echo io.echo) hi").unwrap();
        let name = cmd.name().expect("command name");
        assert_eq!(name, "$()");
        match &cmd {
            CommandNode::Simple(simple) => {
                assert!(simple.name.as_ref().unwrap().parts[0].command.is_some());
            }
            _ => panic!("expected simple command"),
        }

        let cmd = parse_line("echo hi > $(echo out.txt)").unwrap();
        assert!(cmd.redirects()[0].file.parts[0].command.is_some());
    }

    #[test]
    fn quoted_and_escaped_substitutions_stay_literal() {
        let cmd = parse_line("echo '$(echo hi)'").unwrap();
        assert_eq!(arg_values(cmd.args()), vec!["$(echo hi)"]);
        assert!(
            cmd.args()[0]
                .parts
                .iter()
                .all(|part| part.command.is_none())
        );

        let cmd = parse_line("echo \\$(echo)").unwrap();
        assert_eq!(arg_values(cmd.args()), vec!["$(echo)"]);
        assert!(
            cmd.args()[0]
                .parts
                .iter()
                .all(|part| part.command.is_none())
        );
    }

    #[test]
    fn rejects_arithmetic_and_backtick_substitution() {
        let vars = std::collections::HashMap::new();
        assert!(parse_pipeline("echo $((1 + 2))", &vars).is_none());
        assert!(parse_pipeline("echo `date`", &vars).is_none());
        // Quoted or escaped forms are ordinary data.
        assert!(parse_pipeline("echo '$((1 + 2))'", &vars).is_some());
        assert!(parse_pipeline("echo \\$((1 + 2))", &vars).is_some());
        assert!(parse_pipeline("echo '`date`'", &vars).is_some());
        assert!(parse_pipeline("echo \\`date\\`", &vars).is_some());

        // A substitution body is a fresh quoting context.
        assert!(parse_pipeline("echo \"$(echo '`date`')\"", &vars).is_some());
        assert!(parse_pipeline("echo \"$(echo '$((1 + 2))')\"", &vars).is_some());
        assert!(parse_pipeline("echo \"$(echo `date`)\"", &vars).is_none());
        assert!(parse_pipeline("echo \"$(echo $((1 + 2)))\"", &vars).is_none());
    }

    #[test]
    fn command_substitution_nests_and_spans_lines() {
        let cmd = parse_line("echo $(echo $(echo deep))").unwrap();
        let body = cmd.args()[0].parts[0].command.as_ref().expect("outer body");
        let inner = body[0].pipeline.commands[0].args()[0].parts[0]
            .command
            .as_ref()
            .expect("inner body");
        assert_eq!(
            inner[0].pipeline.commands[0]
                .name()
                .map(|name| name.as_str()),
            Some("echo")
        );
        assert_eq!(
            arg_values(inner[0].pipeline.commands[0].args()),
            vec!["deep"]
        );

        let vars = std::collections::HashMap::new();
        let entries = parse_pipeline("echo $(echo one\necho two)", &vars).unwrap();
        let body = entries[0].pipeline.commands[0].args()[0].parts[0]
            .command
            .as_ref()
            .expect("body");
        assert_eq!(body.len(), 2);
    }

    #[test]
    fn incomplete_detection_understands_substitution_groups() {
        assert!(is_incomplete("echo $("));
        assert!(is_incomplete("echo $(echo hi"));
        assert!(is_incomplete("echo \"$(echo hi\""));
        assert!(!is_incomplete("echo $(echo hi)"));
        assert!(!is_incomplete("echo \\$(literal"));
        assert!(!is_incomplete("echo '$(literal'"));
    }

    #[test]
    fn quiet_parse_returns_diagnostics_instead_of_printing() {
        assert!(parse_input_quiet("echo ${HOME").is_err());
        assert!(parse_input_quiet("|").is_err());
        assert!(parse_input_quiet("echo hello").unwrap().is_some());
        assert!(parse_input_quiet("# comment").unwrap().is_none());
    }
}
