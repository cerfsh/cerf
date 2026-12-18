use chrono::format::{Item, StrftimeItems};
use rustyline::Prompt;

use crate::engine::ShellState;
use crate::parser;

/// Rustyline measures the plain prompt and prints the styled one. Both have
/// exactly the same visible characters and line layout.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct RenderedPrompt {
    raw: String,
    styled: String,
}

impl Prompt for RenderedPrompt {
    fn raw(&self) -> &str {
        &self.raw
    }

    fn styled(&self) -> &str {
        &self.styled
    }
}

/// Expand prompt syntax once. Inserted values are data, so a directory or
/// command's output containing `$()` or `\u` is never evaluated again.
pub(crate) fn render(template: &str, state: &mut ShellState) -> RenderedPrompt {
    let mut expanded = String::with_capacity(template.len());
    let now = chrono::Local::now();
    let mut index = 0;
    while index < template.len() {
        let rest = &template[index..];
        let ch = rest.chars().next().expect("character boundary");
        if ch == '$' {
            index += expand_dollar(template, index, state, &mut expanded);
            continue;
        }
        if ch != '\\' {
            expanded.push(ch);
            index += ch.len_utf8();
            continue;
        }

        let Some(code) = rest[1..].chars().next() else {
            expanded.push('\\');
            break;
        };
        let mut consumed = 1 + code.len_utf8();
        match code {
            'u' => expanded.push_str(&username(state)),
            'h' | 'H' => {
                let host = sysinfo::System::host_name().unwrap_or_else(|_| "localhost".into());
                expanded.push_str(if code == 'h' {
                    host.split('.').next().unwrap_or("localhost")
                } else {
                    &host
                });
            }
            'w' => expanded.push_str(&working_directory(state, false)),
            'W' => expanded.push_str(&working_directory(state, true)),
            's' => expanded.push_str("cerf"),
            'v' => {
                let mut components = env!("CARGO_PKG_VERSION").split('.');
                expanded.push_str(components.next().unwrap_or("0"));
                expanded.push('.');
                expanded.push_str(components.next().unwrap_or("0"));
            }
            'V' => expanded.push_str(env!("CARGO_PKG_VERSION")),
            'd' => expanded.push_str(&now.format("%a %b %d").to_string()),
            't' => expanded.push_str(&now.format("%H:%M:%S").to_string()),
            'T' => expanded.push_str(&now.format("%I:%M:%S").to_string()),
            '@' => expanded.push_str(&now.format("%I:%M %p").to_string()),
            'A' => expanded.push_str(&now.format("%H:%M").to_string()),
            'D' if rest[consumed..].starts_with('{') => {
                let format_start = consumed + 1;
                if let Some(close) = rest[format_start..].find('}') {
                    consumed = format_start + close + 1;
                    let format = &rest[format_start..consumed - 1];
                    if StrftimeItems::new(format).any(|item| matches!(item, Item::Error)) {
                        expanded.push_str(&rest[..consumed]);
                    } else {
                        let format = if format.is_empty() { "%X" } else { format };
                        expanded.push_str(&now.format(format).to_string());
                    }
                } else {
                    expanded.push_str(rest);
                    break;
                }
            }
            'j' => expanded.push_str(
                &state
                    .jobs
                    .values()
                    .filter(|job| !job.is_done())
                    .count()
                    .to_string(),
            ),
            '#' => expanded.push_str(
                &state
                    .get_var_string("CERF_COMMAND_NUMBER")
                    .unwrap_or_else(|| "0".into()),
            ),
            '!' => expanded.push_str(&state.history.len().saturating_add(1).to_string()),
            '?' => expanded.push_str(&state.last_status.to_string()),
            '$' => expanded.push(if privileged() { '#' } else { '$' }),
            'n' => expanded.push('\n'),
            'r' => expanded.push('\r'),
            'e' => expanded.push('\x1b'),
            'a' => expanded.push('\x07'),
            '\\' => expanded.push('\\'),
            // Readline's old nonprinting delimiters are compatibility syntax,
            // not terminal bytes. ANSI normalization supplies actual widths.
            '[' | ']' => {}
            '0'..='7' => {
                let digits: String = rest[1..]
                    .chars()
                    .take(3)
                    .take_while(|ch| matches!(ch, '0'..='7'))
                    .collect();
                consumed = 1 + digits.len();
                let value = u32::from_str_radix(&digits, 8).expect("octal digits");
                if let Some(ch) = char::from_u32(value) {
                    expanded.push(ch);
                } else {
                    expanded.push_str(&rest[..consumed]);
                }
            }
            _ => expanded.push_str(&rest[..consumed]),
        }
        index += consumed;
    }
    normalize_ansi(&expanded)
}

fn expand_dollar(template: &str, index: usize, state: &ShellState, output: &mut String) -> usize {
    let rest = &template[index..];
    if rest.starts_with("$(") {
        let Some(close) = parser::matching_paren(rest, 1) else {
            eprintln!("cerf: prompt: unclosed command substitution");
            output.push_str(rest);
            return rest.len();
        };
        let consumed = close + 1;
        if rest.starts_with("$((") {
            eprintln!("cerf: prompt: arithmetic expansion is not supported");
            output.push_str(&rest[..consumed]);
            return consumed;
        }
        match parser::parse_input_quiet(&rest[2..close]) {
            Ok(Some(entries)) => {
                let (captured, _) = crate::engine::capture_prompt(&entries, state);
                output.push_str(&captured);
            }
            Ok(None) => {}
            Err(error) => {
                eprintln!("cerf: prompt: {}", error);
                output.push_str(&rest[..consumed]);
            }
        }
        return consumed;
    }

    let Some(next) = rest[1..].chars().next() else {
        output.push('$');
        return 1;
    };
    let consumed = match next {
        '$' | '?' | '#' | '@' | '*' | '0'..='9' => 2,
        '{' => match rest.find('}') {
            Some(close) => {
                let name = &rest[2..close];
                let valid = crate::engine::state::is_valid_name(name)
                    || (!name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()))
                    || matches!(name, "?" | "#" | "@" | "*");
                if !valid {
                    eprintln!(
                        "cerf: prompt: unsupported parameter expansion: {}",
                        &rest[..=close]
                    );
                    output.push_str(&rest[..=close]);
                    return close + 1;
                }
                close + 1
            }
            None => {
                eprintln!("cerf: prompt: bad substitution: missing '}}'");
                output.push_str(rest);
                return rest.len();
            }
        },
        ch if ch.is_ascii_alphabetic() || ch == '_' => {
            1 + rest[1..]
                .bytes()
                .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
                .count()
        }
        _ => {
            output.push('$');
            return 1;
        }
    };
    output.push_str(&parser::expand_vars_in_state(&rest[..consumed], state));
    consumed
}

fn username(state: &ShellState) -> String {
    state
        .get_var_string("USER")
        .or_else(|| state.get_var_string("USERNAME"))
        .unwrap_or_else(|| "user".into())
}

fn working_directory(state: &ShellState, basename: bool) -> String {
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let home = state
        .get_var_string("HOME")
        .map(std::path::PathBuf::from)
        .or_else(dirs::home_dir);
    if let Some(home) = &home
        && cwd == *home
    {
        return "~".into();
    }
    if basename && let Some(name) = cwd.file_name() {
        return name.to_string_lossy().into_owned();
    }
    if let Some(home) = home
        && !home.as_os_str().is_empty()
        && let Ok(relative) = cwd.strip_prefix(home)
    {
        return format!("~{}{}", std::path::MAIN_SEPARATOR, relative.display());
    }
    cwd.to_string_lossy().into_owned()
}

fn privileged() -> bool {
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no preconditions and does not mutate process state.
        unsafe { nix::libc::geteuid() == 0 }
    }
    #[cfg(not(unix))]
    {
        false
    }
}

/// Keep numeric/semicolon SGR colors, the common subset understood by both
/// Rustyline terminal backends. Strip OSC (including hyperlinks), cursor
/// movement, and other controls that would invalidate the editor's layout.
fn normalize_ansi(input: &str) -> RenderedPrompt {
    let mut raw = String::with_capacity(input.len());
    let mut styled = String::with_capacity(input.len());
    let mut index = 0;
    while index < input.len() {
        let rest = &input[index..];
        let ch = rest.chars().next().expect("character boundary");
        if ch == '\x1b' || ch == '\u{009b}' || ch == '\u{009d}' {
            let (consumed, keep) = ansi_sequence(rest);
            if keep {
                styled.push_str(&rest[..consumed]);
            }
            index += consumed;
            continue;
        }
        match ch {
            '\n' | '\r' | '\t' => {
                raw.push(ch);
                styled.push(ch);
            }
            '\x07' => styled.push(ch),
            ch if ch.is_control() => {}
            _ => {
                raw.push(ch);
                styled.push(ch);
            }
        }
        index += ch.len_utf8();
    }
    RenderedPrompt { raw, styled }
}

fn ansi_sequence(input: &str) -> (usize, bool) {
    let (prefix, kind) = if input.starts_with("\x1b[") || input.starts_with('\u{009b}') {
        (2, '[')
    } else if input.starts_with("\x1b]") || input.starts_with('\u{009d}') {
        (2, ']')
    } else if input.starts_with("\x1bP")
        || input.starts_with("\x1bX")
        || input.starts_with("\x1b^")
        || input.starts_with("\x1b_")
    {
        (2, 'P')
    } else {
        // Other ESC sequences consist of optional intermediate bytes and a
        // final byte. Stop before visible text following an incomplete ESC.
        let mut end = 1;
        for byte in input.as_bytes().iter().skip(1) {
            if (0x20..=0x2f).contains(byte) {
                end += 1;
            } else {
                if (0x30..=0x7e).contains(byte) {
                    end += 1;
                }
                break;
            }
        }
        return (end, false);
    };

    if kind == '[' {
        for (offset, ch) in input[prefix..].char_indices() {
            if ('\u{0040}'..='\u{007e}').contains(&ch) {
                let end = prefix + offset + ch.len_utf8();
                let parameters = &input[prefix..prefix + offset];
                let keep = input.starts_with("\x1b[")
                    && ch == 'm'
                    && parameters
                        .bytes()
                        .all(|byte| byte.is_ascii_digit() || byte == b';');
                return (end, keep);
            }
            if !('\u{0020}'..='\u{003f}').contains(&ch) {
                return (prefix + offset, false);
            }
        }
        return (input.len(), false);
    }

    let mut index = prefix;
    while index < input.len() {
        let rest = &input[index..];
        let ch = rest.chars().next().expect("character boundary");
        let terminator = if ch == '\x07' && kind == ']' {
            Some(1)
        } else if rest.starts_with("\x1b\\") {
            Some(2)
        } else if ch == '\u{009c}' {
            Some(ch.len_utf8())
        } else {
            None
        };
        if let Some(length) = terminator {
            return (index + length, false);
        }
        index += ch.len_utf8();
    }
    (input.len(), false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::state::Variable;

    #[test]
    fn prompt_expansion_is_single_pass_and_preserves_status() {
        let mut state = ShellState::new();
        state.set_var(
            "USER",
            Variable::new_string("literal \\w $(not-a-command) $USER".into()),
        );
        state.set_var(
            "CERF_PROMPT_DATA",
            Variable::new_string("\\u $(not-a-command) $USER".into()),
        );
        state.last_status = 23;
        state.last_substitution_status = Some(17);
        let result = render(
            "\\u | $CERF_PROMPT_DATA | ${CERF_PROMPT_DATA} | \\?",
            &mut state,
        );
        assert_eq!(
            result.raw(),
            "literal \\w $(not-a-command) $USER | \\u $(not-a-command) $USER | \\u $(not-a-command) $USER | 23"
        );
        assert_eq!(state.last_status, 23);
        assert_eq!(state.last_substitution_status, Some(17));
    }

    #[test]
    fn dollar_escape_and_display_quotes_are_literal() {
        let mut state = ShellState::new();
        state.set_var("CERF_PROMPT_DATA", Variable::new_string("value".into()));
        assert_eq!(
            render(
                "'${CERF_PROMPT_DATA}' \"$CERF_PROMPT_DATA\" $$()",
                &mut state
            )
            .raw(),
            "'value' \"value\" $()"
        );
        assert_eq!(
            render("\\$(literal)", &mut state).raw(),
            if privileged() {
                "#(literal)"
            } else {
                "$(literal)"
            }
        );
    }

    #[test]
    fn expands_counts_versions_and_basic_escapes() {
        let mut state = ShellState::new();
        state.history.clear();
        state.history.push("one".into());
        state.set_var("CERF_COMMAND_NUMBER", Variable::new_string("12".into()));
        let result = render("\\s \\v \\V \\# \\! \\j \\101 \\\\ \\n\\r", &mut state);
        let version = env!("CARGO_PKG_VERSION");
        let short = version.split('.').take(2).collect::<Vec<_>>().join(".");
        assert_eq!(
            result.raw(),
            format!("cerf {short} {version} 12 2 0 A \\ \n\r")
        );
    }

    #[test]
    fn unknown_and_incomplete_syntax_remains_literal() {
        let mut state = ShellState::new();
        for template in [
            "\\q",
            "trailing\\",
            "\\D",
            "\\D{",
            "\\D{%Q}",
            "${MISSING",
            "${MISSING:-default}",
            "${}",
            "$(unclosed",
            "$(|)",
            "$((1+2))",
        ] {
            assert_eq!(render(template, &mut state).raw(), template);
        }
    }

    #[test]
    fn date_formatting_validates_formats_before_display() {
        let mut state = ShellState::new();
        assert_eq!(render("\\D{year=%%Y}", &mut state).raw(), "year=%Y");
        let formatted = render("\\D{%Y-%m-%d} \\A", &mut state);
        assert_eq!(formatted.raw().len(), 16);
        assert_eq!(&formatted.raw()[4..5], "-");
        assert_eq!(&formatted.raw()[13..14], ":");
    }

    #[test]
    fn keeps_portable_colors_and_strips_hyperlinks() {
        let result = normalize_ansi(
            "\x01\x1b[1;38;2;1;2;3m\x02界\x1b[0m \x1b]8;;https://example.com\x1b\\link\x1b]8;;\x07\n> ",
        );
        assert_eq!(result.raw(), "界 link\n> ");
        assert_eq!(result.styled(), "\x1b[1;38;2;1;2;3m界\x1b[0m link\n> ");
        assert!(!result.styled().contains(['\x01', '\x02']));
        assert_eq!(
            normalize_ansi("\x1b[38:2:1:2:3mcolon\x1b[0m").styled(),
            "colon\x1b[0m"
        );
        assert_eq!(normalize_ansi("\u{009b}31mC1").styled(), "C1");
    }

    #[test]
    fn drops_terminal_motion_titles_and_incomplete_controls() {
        let result = normalize_ansi("a\x1b[2Jb\x1b[4Dc\x1b]0;title\x07d\x1bPignored\x1b\\e\x1b[31");
        assert_eq!(result.raw(), "abcde");
        assert_eq!(result.styled(), "abcde");
        assert_eq!(normalize_ansi("\x1b[界").raw(), "界");
        assert_eq!(normalize_ansi("x\x1b").raw(), "x");
    }

    #[test]
    fn markers_do_not_hide_printable_text_and_bell_is_styled_only() {
        let mut state = ShellState::new();
        let result = render("\\[text\\]\\a\\e[32mgreen\\e[0m", &mut state);
        assert_eq!(result.raw(), "textgreen");
        assert_eq!(result.styled(), "text\x07\x1b[32mgreen\x1b[0m");
    }
}
