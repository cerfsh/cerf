use crate::parser::{Arg, CommandEntry, CommandNode, Connector, Pipeline, Redirect, RedirectKind};

/// Render a command list as shell source that preserves parsing semantics.
///
/// This is used both for display and for handing commands to a `cerf -c`
/// child. Unlike a display-only formatter it must keep word-part metadata
/// (variable expansion and glob quoting), redirects, connectors, and
/// background flags intact.
pub fn format_list(entries: &[CommandEntry]) -> String {
    let mut out = String::new();
    for (index, entry) in entries.iter().enumerate() {
        if index > 0 {
            match entry.connector {
                Some(Connector::And) => out.push_str(" && "),
                Some(Connector::Or) => out.push_str(" || "),
                Some(Connector::Semi) => out.push_str(" ; "),
                Some(Connector::Amp) => out.push_str(" & "),
                // A background pipeline already emitted its `&`; a plain
                // separator keeps the next command from being glued to it.
                None => out.push(' '),
            }
        }
        out.push_str(&format_pipeline(&entry.pipeline));
    }
    out
}

pub fn format_pipeline(pipeline: &Pipeline) -> String {
    let mut out = pipeline
        .commands
        .iter()
        .map(format_node)
        .collect::<Vec<_>>()
        .join(" | ");
    if pipeline.background {
        out.push_str(" &");
    }
    out
}

pub fn format_node(node: &CommandNode) -> String {
    match node {
        CommandNode::Simple(simple) => {
            let mut parts = Vec::new();
            for (name, value) in &simple.assignments {
                parts.push(format!("{}={}", name, format_arg(value)));
            }
            if let Some(name) = &simple.name {
                parts.push(quote_word(name));
            }
            parts.extend(simple.args.iter().map(format_arg));
            let mut rendered = parts.join(" ");
            for redirect in &simple.redirects {
                rendered.push(' ');
                rendered.push_str(&format_redirect(redirect));
            }
            rendered
        }
        CommandNode::If {
            branches,
            else_branch,
            redirects,
        } => {
            let mut rendered = String::new();
            for (index, (condition, body)) in branches.iter().enumerate() {
                if index == 0 {
                    rendered.push_str("if ");
                } else {
                    rendered.push_str(" elif ");
                }
                rendered.push_str(&format_list(condition));
                rendered.push_str(" { ");
                rendered.push_str(&format_list(body));
                rendered.push_str(" }");
            }
            if let Some(body) = else_branch {
                rendered.push_str(" else { ");
                rendered.push_str(&format_list(body));
                rendered.push_str(" }");
            }
            for redirect in redirects {
                rendered.push(' ');
                rendered.push_str(&format_redirect(redirect));
            }
            rendered
        }
        CommandNode::FuncDecl { name, body } => {
            format!("func {} {{ {} }}", name, format_list(body))
        }
        CommandNode::For {
            var,
            items,
            body,
            redirects,
        } => {
            let mut rendered = format!("for {} in", var);
            for item in items {
                rendered.push(' ');
                rendered.push_str(&format_arg(item));
            }
            rendered.push_str(" { ");
            rendered.push_str(&format_list(body));
            rendered.push_str(" }");
            for redirect in redirects {
                rendered.push(' ');
                rendered.push_str(&format_redirect(redirect));
            }
            rendered
        }
        CommandNode::While {
            cond,
            body,
            redirects,
        } => {
            let mut rendered = format!("while {} {{ {} }}", format_list(cond), format_list(body));
            for redirect in redirects {
                rendered.push(' ');
                rendered.push_str(&format_redirect(redirect));
            }
            rendered
        }
        CommandNode::Loop { body, redirects } => {
            let mut rendered = format!("loop {{ {} }}", format_list(body));
            for redirect in redirects {
                rendered.push(' ');
                rendered.push_str(&format_redirect(redirect));
            }
            rendered
        }
        CommandNode::Break => "break".to_string(),
        CommandNode::Continue => "continue".to_string(),
    }
}

/// Render one parsed argument so a child parser reconstructs the same
/// expansion and glob behaviour.
pub fn format_arg(arg: &Arg) -> String {
    if arg.parts.is_empty() {
        // Programmatic arguments have no metadata; treat the value as literal
        // data, matching `expand_arg` without parts.
        return quote_word(&arg.value);
    }

    let mut rendered = String::new();
    for part in &arg.parts {
        if part.text.is_empty() {
            continue;
        }
        if !part.expand {
            rendered.push_str(&single_quote(&part.text));
        } else if part.glob {
            rendered.push_str(&raw_text(&part.text));
        } else {
            rendered.push_str(&double_quote(&part.text));
        }
    }

    if rendered.is_empty() {
        // The word existed but had no content (for example `""`).
        rendered.push_str("''");
    }
    rendered
}

pub fn format_redirect(redirect: &Redirect) -> String {
    if redirect.kind == RedirectKind::FdDup {
        return format!("{}>&{}", redirect.fd, redirect.file);
    }
    let operator = match redirect.kind {
        RedirectKind::StdoutOverwrite => {
            if redirect.fd == 1 {
                ">".to_string()
            } else {
                format!("{}>", redirect.fd)
            }
        }
        RedirectKind::StdoutAppend => {
            if redirect.fd == 1 {
                ">>".to_string()
            } else {
                format!("{}>>", redirect.fd)
            }
        }
        RedirectKind::StdinFrom => {
            if redirect.fd == 0 {
                "<".to_string()
            } else {
                format!("{}<", redirect.fd)
            }
        }
        RedirectKind::FdDup => unreachable!(),
    };
    format!("{} {}", operator, quote_word(&redirect.file))
}

/// Quote a literal word so the rendered command is unambiguous.
pub(crate) fn quote_word(word: &str) -> String {
    if !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,^".contains(c))
    {
        return word.to_string();
    }
    single_quote(word)
}

fn single_quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', "'\\''"))
}

fn double_quote(text: &str) -> String {
    let mut quoted = String::with_capacity(text.len() + 2);
    quoted.push('"');
    for ch in text.chars() {
        match ch {
            '\\' | '"' => {
                quoted.push('\\');
                quoted.push(ch);
            }
            _ => quoted.push(ch),
        }
    }
    quoted.push('"');
    quoted
}

/// Emit text that was originally unquoted. Backslash-escape only characters
/// that would change tokenization; expansion and glob characters stay active.
fn raw_text(text: &str) -> String {
    let mut rendered = String::with_capacity(text.len());
    for ch in text.chars() {
        if matches!(
            ch,
            ' ' | '\t'
                | '\r'
                | '\n'
                | '"'
                | '\''
                | ';'
                | '&'
                | '|'
                | '>'
                | '<'
                | '('
                | ')'
                | '{'
                | '}'
                | '#'
                | '\\'
        ) {
            rendered.push('\\');
        }
        rendered.push(ch);
    }
    rendered
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn round_trip(input: &str) {
        let entries = crate::parser::parse_pipeline(input, &HashMap::new())
            .unwrap_or_else(|| panic!("failed to parse {input:?}"));
        let rendered = format_list(&entries);
        let reparsed = crate::parser::parse_pipeline(&rendered, &HashMap::new())
            .unwrap_or_else(|| panic!("failed to reparse {rendered:?} from {input:?}"));
        assert_eq!(entries, reparsed, "round trip through {rendered:?}");
    }

    #[test]
    fn renders_words_redirections_and_connectors() {
        for input in [
            "io.echo hello",
            "io.echo 'a b' \"c $D\" d\\ e",
            "X=1 Y='two words' io.echo $X \"$Y\"",
            "io.echo a*b \"c*\" > out.txt 2>> err.txt",
            "io.echo hi | str.trim && io.echo done",
            "io.echo background & io.echo next",
            "if test.true { io.echo yes } else { io.echo no }",
            "for x in a b { io.echo $x }",
            "while test.false { io.echo never }",
            "loop { break }",
            "func f { io.echo \"$1\" }; f hi",
        ] {
            round_trip(input);
        }
    }

    #[test]
    fn renders_empty_and_quoted_words_as_one_argument() {
        let entries = crate::parser::parse_pipeline("io.echo '' \"\"", &HashMap::new()).unwrap();
        let rendered = format_list(&entries);
        assert_eq!(rendered, "io.echo '' ''");
        assert_eq!(
            crate::parser::parse_pipeline(&rendered, &HashMap::new()).unwrap(),
            entries
        );
    }

    #[test]
    fn quote_word_handles_single_quotes() {
        assert_eq!(quote_word("a'b"), "'a'\\''b'");
        assert_eq!(quote_word(""), "''");
        assert_eq!(quote_word("plain-word"), "plain-word");
    }
}
