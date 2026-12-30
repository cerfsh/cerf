use nom::{
    IResult, Parser,
    branch::alt,
    bytes::complete::{is_not, tag, take_while, take_while1},
    character::complete::{char, line_ending, multispace0, multispace1, space0, space1},
    multi::many1,
    sequence::{delimited, preceded},
};

use super::ast::{
    Arg, CommandEntry, CommandNode, Connector, Pipeline, Redirect, RedirectKind, SimpleCommand,
    WordPart,
};

// ── Low-level nom parsers ──────────────────────────────────────────────────

/// Append `ch` to `parts`, coalescing runs that share the same flags.
fn push_part(parts: &mut Vec<WordPart>, ch: char, expand: bool, glob: bool) {
    match parts.last_mut() {
        Some(part) if part.command.is_none() && part.expand == expand && part.glob == glob => {
            part.text.push(ch)
        }
        _ => parts.push(WordPart::text(ch.to_string(), expand, glob)),
    }
}

fn push_str_part(parts: &mut Vec<WordPart>, text: &str, expand: bool, glob: bool) {
    if text.is_empty() {
        return;
    }
    match parts.last_mut() {
        Some(part) if part.command.is_none() && part.expand == expand && part.glob == glob => {
            part.text.push_str(text)
        }
        _ => parts.push(WordPart::text(text.to_string(), expand, glob)),
    }
}

/// Append a part without flattening its command-substitution metadata.
fn push_word_part(parts: &mut Vec<WordPart>, part: WordPart) {
    if part.command.is_some() {
        parts.push(part);
    } else {
        push_str_part(parts, &part.text, part.expand, part.glob);
    }
}

/// Parse a double-quoted string: `"…"`.
///
/// Variable references stay in the text for run-time expansion; `\$`, `\"`,
/// `\\` and `\<newline>` become literal characters that are never expanded.
fn parse_double_quoted(input: &str) -> IResult<&str, Vec<WordPart>> {
    let rest = input.strip_prefix('"').ok_or_else(|| {
        nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
    })?;
    let mut rest = rest;
    let mut parts = Vec::new();

    loop {
        if rest.is_empty() {
            return Err(nom::Err::Error(nom::error::Error::new(
                input,
                nom::error::ErrorKind::Char,
            )));
        }
        if let Some(after) = rest.strip_prefix('"') {
            return Ok((after, parts));
        }
        if rest.starts_with("$(") {
            let (after, part) = parse_substitution_part(rest, false)?;
            parts.push(part);
            rest = after;
            continue;
        }
        if let Some(after) = rest.strip_prefix('\\') {
            let mut chars = after.chars();
            match chars.next() {
                Some(next @ ('$' | '"' | '\\')) => {
                    push_part(&mut parts, next, false, false);
                    rest = &after[next.len_utf8()..];
                }
                Some('\n') => {
                    rest = &after[1..];
                }
                _ => {
                    push_part(&mut parts, '\\', true, false);
                    rest = after;
                }
            }
            continue;
        }
        let ch = rest.chars().next().expect("non-empty");
        // Characters inside double quotes expand but are never glob syntax.
        push_part(&mut parts, ch, true, false);
        rest = &rest[ch.len_utf8()..];
    }
}

/// Parse a single-quoted string: `'…'` — returns the content without quotes.
/// Single quotes suppress ALL expansion (POSIX behaviour) and may be empty.
fn parse_single_quoted(input: &str) -> IResult<&str, Vec<WordPart>> {
    let rest = input.strip_prefix('\'').ok_or_else(|| {
        nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
    })?;
    let end = rest.find('\'').ok_or_else(|| {
        nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
    })?;
    let content = &rest[..end];
    let parts = if content.is_empty() {
        Vec::new()
    } else {
        vec![WordPart::text(content, false, false)]
    };
    Ok((&rest[end + 1..], parts))
}

/// Parse `$(...)` into a word part. `glob` records whether the substitution
/// appeared outside quotes.
fn parse_substitution_part(input: &str, glob: bool) -> IResult<&str, WordPart> {
    if !input.starts_with("$(") {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Tag,
        )));
    }
    let close = super::matching_paren(input, 1).ok_or_else(|| {
        nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
    })?;
    let body = &input[2..close];
    let entries = if body.trim().is_empty() {
        Vec::new()
    } else {
        let (rest, entries) = parse_command_list(body)?;
        if !rest.trim().is_empty() {
            return Err(nom::Err::Error(nom::error::Error::new(
                body,
                nom::error::ErrorKind::Tag,
            )));
        }
        entries
    };
    Ok((&input[close + 1..], WordPart::substitution(entries, glob)))
}

const UNQUOTED_STOP: &[char] = &[' ', '\t', '\r', '\n', '"', '\'', ';', '&', '|', '>', '<'];

/// Parse an unquoted run of ordinary characters.
///
/// Stops at whitespace, quotes, and shell meta-characters. A backslash makes
/// the following character literal and protected from expansion.
fn parse_unquoted(input: &str) -> IResult<&str, Vec<WordPart>> {
    let mut parts = Vec::new();
    let mut rest = input;
    let mut consumed = false;

    while let Some(ch) = rest.chars().next() {
        if UNQUOTED_STOP.contains(&ch) {
            break;
        }
        if ch == '$' && rest.as_bytes().get(1) == Some(&b'(') {
            break;
        }
        if ch == '\\' {
            let mut chars = rest[1..].chars();
            match chars.next() {
                Some('\n') => {
                    rest = &rest[2..];
                }
                Some(next) => {
                    push_part(&mut parts, next, false, false);
                    rest = &rest[1 + next.len_utf8()..];
                    consumed = true;
                }
                None => {
                    // Trailing backslash: keep it literally.
                    push_part(&mut parts, '\\', false, false);
                    rest = &rest[1..];
                    consumed = true;
                }
            }
            continue;
        }
        push_part(&mut parts, ch, true, true);
        rest = &rest[ch.len_utf8()..];
        consumed = true;
    }

    if !consumed {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::TakeWhile1,
        )));
    }
    Ok((rest, parts))
}

/// One top-level construct inside a word and whether it was quoted.
type Piece = (Vec<WordPart>, bool);

fn parse_piece(input: &str) -> IResult<&str, Piece> {
    alt((
        nom::combinator::map(parse_double_quoted, |parts| (parts, true)),
        nom::combinator::map(parse_single_quoted, |parts| (parts, true)),
        nom::combinator::map(
            |input| parse_substitution_part(input, true),
            |part| (vec![part], false),
        ),
        nom::combinator::map(parse_unquoted, |parts| (parts, false)),
    ))
    .parse(input)
}

/// Parse one "word" (shell argument/token).
///
/// A word is one or more adjacent segments where each segment is one of:
/// - an unquoted run (no whitespace / meta-chars)
/// - a `'…'` single-quoted string
/// - a `"…"` double-quoted string
///
/// Adjacent segments are concatenated, so `foo'bar baz'"qux"` → `foobar bazqux`.
/// This matches POSIX sh tokenisation.
///
/// Returns an [`Arg`] whose `quoted` is `true` only when the **entire** word
/// consists of a single quoted construct (e.g. `"hello"` or `''`).
pub fn parse_arg(input: &str) -> IResult<&str, Arg> {
    let (mut rest, first) = parse_piece(input)?;

    let mut parts = first.0;
    let mut constructs = 1u32;
    let first_quoted = first.1;

    // Greedily consume further adjacent segments (no whitespace between them).
    while let Ok((after, piece)) = parse_piece(rest) {
        for part in piece.0 {
            push_word_part(&mut parts, part);
        }
        constructs += 1;
        rest = after;
    }

    let quoted = constructs == 1 && first_quoted;

    Ok((rest, Arg::from_parts(parts, quoted)))
}

/// Parse one "word" as an [`Arg`] (used for redirect targets).
pub fn parse_word(input: &str) -> IResult<&str, Arg> {
    parse_arg(input)
}

// ── Redirect parsing ──────────────────────────────────────────────────────

/// Parse a single redirect: an optional descriptor number, an operator
/// (`>>`, `>`, or `<`), and either a filename or `&M` for descriptor
/// duplication.
///
/// Examples: `> out`, `2> err`, `2>> err`, `3< in`, `2>&1`.
fn parse_redirect(input: &str) -> IResult<&str, Redirect> {
    let (input, _) = multispace0(input)?;
    let (input, fd_digits) = take_while(|c: char| c.is_ascii_digit()).parse(input)?;
    let (input, kind) = alt((
        nom::combinator::map(tag(">>"), |_| RedirectKind::StdoutAppend),
        nom::combinator::map(char('>'), |_| RedirectKind::StdoutOverwrite),
        nom::combinator::map(char('<'), |_| RedirectKind::StdinFrom),
    ))
    .parse(input)?;

    let fd = if fd_digits.is_empty() {
        if kind == RedirectKind::StdinFrom {
            0
        } else {
            1
        }
    } else {
        match fd_digits.parse::<i32>() {
            Ok(fd) if fd >= 0 => fd,
            _ => {
                return Err(nom::Err::Error(nom::error::Error::new(
                    fd_digits,
                    nom::error::ErrorKind::Digit,
                )));
            }
        }
    };

    // `N>&M` / `N<&M`: duplicate descriptor M onto N. The direction is
    // implied by which descriptor is being replaced.
    if let Some(after_amp) = input.strip_prefix('&') {
        let (after_amp, target) = take_while1(|c: char| c.is_ascii_digit()).parse(after_amp)?;
        return Ok((
            after_amp,
            Redirect {
                fd,
                kind: RedirectKind::FdDup,
                file: Arg::plain(target.to_string()),
            },
        ));
    }

    let (input, _) = multispace0(input)?;
    let (input, file) = parse_word(input)?;
    Ok((input, Redirect { fd, kind, file }))
}

// ── Assignment parsing ────────────────────────────────────────────────────

/// Parse a shell assignment: `VAR=VALUE`.
fn parse_assignment(input: &str) -> IResult<&str, (String, Arg)> {
    let (input, name) = is_not(" \t\r\n\"';& |=><")(input)?;
    if name.is_empty() {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Tag,
        )));
    }
    let (input, _) = char('=')(input)?;
    let (input, value) = match parse_arg(input) {
        Ok((rest, arg)) => (rest, arg),
        Err(_) => (input, Arg::plain("")),
    };
    Ok((input, (name.to_string(), value)))
}

// ── Single command (with redirects) ───────────────────────────────────────

pub const RESERVED_WORDS: &[&str] = &[
    "if", "elif", "else", "func", "for", "in", "while", "loop", "break", "continue", "{", "}", "!",
];

pub fn is_reserved_word(word: &str) -> bool {
    RESERVED_WORDS.contains(&word)
}

pub fn parse_simple_command(input: &str) -> IResult<&str, SimpleCommand> {
    let (mut rest, _) = space0(input)?;

    let mut assignments: Vec<(String, Arg)> = Vec::new();

    // Parse zero or more assignments first.
    while let Ok((after_assign, assign)) = parse_assignment(rest) {
        assignments.push(assign);
        let (after_space, _) = space0(after_assign)?;
        rest = after_space;
    }

    // Parse the command name (optional if assignments are present).
    let (after_name, name) = match parse_arg(rest) {
        Ok((after, arg)) => {
            if !arg.quoted && is_reserved_word(&arg.value) {
                // Return an error if a reserved word is used unquoted as a command name.
                return Err(nom::Err::Error(nom::error::Error::new(
                    rest,
                    nom::error::ErrorKind::Tag,
                )));
            }
            (after, Some(arg))
        }
        Err(e) => {
            if assignments.is_empty() {
                return Err(e);
            } else {
                (rest, None)
            }
        }
    };
    rest = after_name;

    let mut args: Vec<Arg> = Vec::new();
    let mut redirects: Vec<Redirect> = Vec::new();

    // Parse arguments and redirects interleaved, until we hit a connector or
    // pipe or end-of-input.
    loop {
        // Check if the next word is a brace
        if let Ok((r2, _)) = space0::<_, nom::error::Error<&str>>(rest)
            && (r2.starts_with('{') || r2.starts_with('}'))
        {
            break;
        }

        // Try redirects first (they start with > or <)
        if let Ok((after_redir, redir)) = parse_redirect(rest) {
            redirects.push(redir);
            rest = after_redir;
            continue;
        }

        // Try an argument preceded by whitespace
        if let Ok((after_arg, arg)) = preceded(space1, parse_arg).parse(rest) {
            args.push(arg);
            rest = after_arg;
            continue;
        }

        // Nothing left to consume for this command
        break;
    }

    let (rest, _) = space0(rest)?;

    Ok((
        rest,
        SimpleCommand {
            assignments,
            name,
            args,
            redirects,
        },
    ))
}

// ── Block, If, and Func parsing ──────────────────────────────────────────

/// Parse a block of commands `{ ... }`, returning `Vec<CommandEntry>`.
fn parse_block_body(input: &str) -> IResult<&str, Vec<CommandEntry>> {
    let (input, _) = delimited(multispace0, char('{'), multispace0).parse(input)?;

    // If empty block
    if input.starts_with('}') {
        let (input, _) = char('}')(input)?;
        return Ok((input, Vec::new()));
    }

    let (input, entries) = parse_command_list(input)?;
    // Only spaces may follow the closing brace. The newline is left in
    // place so the enclosing command list treats it as an implicit `;`.
    let (input, _) = delimited(multispace0, char('}'), space0).parse(input)?;
    Ok((input, entries))
}

/// Parse an `if` command.
fn parse_if_command(input: &str) -> IResult<&str, CommandNode> {
    let (input, _) = nom::bytes::complete::tag("if")(input)?;
    let (input, _) = multispace1(input)?;

    let (input, cond) = parse_command_list(input)?;
    let (input, body) = parse_block_body(input)?;

    let mut branches = vec![(cond, body)];
    let mut rest = input;
    let mut else_branch = None;

    loop {
        let (r, _) = multispace0(rest)?;
        if let Ok((r2, _)) =
            nom::bytes::complete::tag::<_, _, nom::error::Error<&str>>("elif").parse(r)
        {
            let (r3, _) = multispace1(r2)?;
            let (r4, elif_cond) = parse_command_list(r3)?;
            let (r5, elif_body) = parse_block_body(r4)?;
            branches.push((elif_cond, elif_body));
            rest = r5;
        } else if let Ok((r2, _)) =
            nom::bytes::complete::tag::<_, _, nom::error::Error<&str>>("else").parse(r)
        {
            let (r3, _) = multispace0(r2)?;
            let (r4, e_body) = parse_block_body(r3)?;
            else_branch = Some(e_body);
            rest = r4;
            break;
        } else {
            break;
        }
    }

    let mut redirects = Vec::new();
    while let Ok((new_rest, redir)) = parse_redirect(rest) {
        redirects.push(redir);
        rest = new_rest;
    }

    Ok((
        rest,
        CommandNode::If {
            branches,
            else_branch,
            redirects,
        },
    ))
}

/// Parse a `func` declaration.
fn parse_func_decl(input: &str) -> IResult<&str, CommandNode> {
    let (input, _) = nom::bytes::complete::tag("func")(input)?;
    let (input, _) = multispace1(input)?;
    let (input, name_str) = is_not(" \t\r\n{")(input)?;
    let name = name_str.trim().to_string();
    let (input, body) = parse_block_body(input)?;

    Ok((input, CommandNode::FuncDecl { name, body }))
}

/// Parse a `for` loop command.
fn parse_for_command(input: &str) -> IResult<&str, CommandNode> {
    let (input, _) = nom::bytes::complete::tag("for")(input)?;
    let (input, _) = multispace1(input)?;
    let (input, var_str) = is_not(" \t\r\n")(input)?;
    let var = var_str.trim().to_string();
    let (input, _) = multispace1(input)?;
    let (input, _) = nom::bytes::complete::tag("in")(input)?;
    let (mut rest, _) = multispace1(input)?;

    let mut items = Vec::new();
    loop {
        if let Ok((r, _)) = multispace0::<_, nom::error::Error<&str>>(rest)
            && r.starts_with('{')
        {
            rest = r;
            break;
        }

        match parse_arg(rest) {
            Ok((after_arg, arg)) => {
                items.push(arg);
                let (after_space, _) = multispace0(after_arg)?;
                rest = after_space;
            }
            Err(_) => break, // Fallback if no arg can be parsed
        }
    }

    let (mut rest, body) = parse_block_body(rest)?;

    let mut redirects = Vec::new();
    while let Ok((new_rest, redir)) = parse_redirect(rest) {
        redirects.push(redir);
        rest = new_rest;
    }

    Ok((
        rest,
        CommandNode::For {
            var,
            items,
            body,
            redirects,
        },
    ))
}

/// Parse a `while` loop command.
fn parse_while_command(input: &str) -> IResult<&str, CommandNode> {
    let (input, _) = nom::bytes::complete::tag("while")(input)?;
    let (input, _) = multispace1(input)?;

    let (input, cond) = parse_command_list(input)?;
    let (input, body) = parse_block_body(input)?;
    let mut rest = input;
    let mut redirects = Vec::new();
    while let Ok((new_rest, redir)) = parse_redirect(rest) {
        redirects.push(redir);
        rest = new_rest;
    }

    Ok((
        rest,
        CommandNode::While {
            cond,
            body,
            redirects,
        },
    ))
}

/// Parse a `loop` command.
fn parse_loop_command(input: &str) -> IResult<&str, CommandNode> {
    let (input, _) = nom::bytes::complete::tag("loop")(input)?;
    let (input, _) = multispace0(input)?;
    let (input, body) = parse_block_body(input)?;
    let mut rest = input;
    let mut redirects = Vec::new();
    while let Ok((new_rest, redir)) = parse_redirect(rest) {
        redirects.push(redir);
        rest = new_rest;
    }

    Ok((rest, CommandNode::Loop { body, redirects }))
}

/// True when a keyword ends at `input`: at end of input or before a shell
/// delimiter. Keeps commands such as `breakfast` from parsing as `break`.
fn keyword_boundary(input: &str) -> bool {
    input.chars().next().is_none_or(|c| {
        c.is_whitespace() || matches!(c, ';' | '&' | '|' | '{' | '}' | '(' | ')' | '<' | '>')
    })
}

/// Parse a `break` command.
fn parse_break_command(input: &str) -> IResult<&str, CommandNode> {
    let (input, _) = nom::bytes::complete::tag("break")(input)?;
    if !keyword_boundary(input) {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Tag,
        )));
    }
    Ok((input, CommandNode::Break))
}

/// Parse a `continue` command.
fn parse_continue_command(input: &str) -> IResult<&str, CommandNode> {
    let (input, _) = nom::bytes::complete::tag("continue")(input)?;
    if !keyword_boundary(input) {
        return Err(nom::Err::Error(nom::error::Error::new(
            input,
            nom::error::ErrorKind::Tag,
        )));
    }
    Ok((input, CommandNode::Continue))
}

/// Parse a subshell `( list )` with optional trailing redirects.
fn parse_subshell(input: &str) -> IResult<&str, CommandNode> {
    let close = super::matching_paren(input, 0).ok_or_else(|| {
        nom::Err::Error(nom::error::Error::new(input, nom::error::ErrorKind::Char))
    })?;
    let body = &input[1..close];
    let entries = if body.trim().is_empty() {
        Vec::new()
    } else {
        let (rest, entries) = parse_command_list(body)?;
        if !rest.trim().is_empty() {
            return Err(nom::Err::Error(nom::error::Error::new(
                body,
                nom::error::ErrorKind::Tag,
            )));
        }
        entries
    };

    let mut rest = &input[close + 1..];
    let mut redirects = Vec::new();
    while let Ok((new_rest, redirect)) = parse_redirect(rest) {
        redirects.push(redirect);
        rest = new_rest;
    }

    Ok((
        rest,
        CommandNode::Subshell {
            body: entries,
            redirects,
        },
    ))
}

/// Parse any command node (if, func, subshell, or simple).
pub fn parse_command_node(input: &str) -> IResult<&str, CommandNode> {
    // A leading `(` is a hard subshell error when unmatched; falling back to
    // the simple-command parser would turn it into a literal command name.
    if input.starts_with('(') {
        return parse_subshell(input);
    }
    alt((
        parse_if_command,
        parse_func_decl,
        parse_for_command,
        parse_while_command,
        parse_loop_command,
        parse_break_command,
        parse_continue_command,
        nom::combinator::map(parse_simple_command, CommandNode::Simple),
    ))
    .parse(input)
}

// ── Pipeline expression (cmd | cmd | …) ──────────────────────────────────

/// Parse a pipeline: `[!] command (| command)*`.
pub fn parse_pipeline_expr(input: &str) -> IResult<&str, Pipeline> {
    let (input, _) = multispace0(input)?;

    // Check for logical NOT operator '!'
    let (rest, negated) = if let Some(after_bang) = input.strip_prefix('!') {
        // '!' must be its own token or followed by whitespace
        if after_bang.is_empty() || after_bang.starts_with(char::is_whitespace) {
            (after_bang, true)
        } else {
            (input, false)
        }
    } else {
        (input, false)
    };

    // Whitespace before a command node is significant for the `(` subshell
    // check, which happens before the simple-command fallback.
    let (rest, _) = multispace0(rest)?;
    let (mut rest, first) = parse_command_node(rest)?;
    let mut commands = vec![first];

    loop {
        let trimmed = rest.trim_start();
        // A pipe is a single `|` NOT followed by another `|` (that would be `||`).
        if trimmed.starts_with('|') && !trimmed.starts_with("||") {
            let after_pipe = trimmed[1..].trim_start();
            match parse_command_node(after_pipe) {
                Ok((after_cmd, cmd)) => {
                    commands.push(cmd);
                    rest = after_cmd;
                }
                Err(_) => break,
            }
        } else {
            break;
        }
    }

    Ok((
        rest,
        Pipeline {
            commands,
            negated,
            background: false,
        },
    ))
}

// ── Connector parsing ─────────────────────────────────────────────────────

/// Parse a connector operator: `&&`, `||`, or `;`.
pub fn parse_connector(input: &str) -> IResult<&str, Connector> {
    let (input, _) = space0(input)?;
    alt((
        // Two-character operators must come before single-character ones.
        nom::combinator::map(nom::bytes::complete::tag("&&"), |_| Connector::And),
        nom::combinator::map(nom::bytes::complete::tag("||"), |_| Connector::Or),
        nom::combinator::map(char(';'), |_| Connector::Semi),
        nom::combinator::map(char('&'), |_| Connector::Amp),
        // Newlines act as implicit semicolons
        nom::combinator::map(many1(preceded(space0, line_ending)), |_| Connector::Semi),
    ))
    .parse(input)
}

// ── Command List parsing ──────────────────────────────────────────────────

/// Parses a list of `CommandEntry`s, separating by connectors. Stops before `}` or EOF.
pub fn parse_command_list(input: &str) -> IResult<&str, Vec<CommandEntry>> {
    let mut rest = input;
    let mut entries = Vec::new();

    // Parse the first pipeline
    let (after_first, first_pipeline) = parse_pipeline_expr(rest)?;
    rest = after_first;

    let mut current_pipeline = first_pipeline;
    let mut current_connector = None;

    loop {
        let (r, _) = space0(rest)?;
        if r.is_empty() || r.starts_with('}') || r.starts_with('{') {
            entries.push(CommandEntry {
                connector: current_connector,
                pipeline: current_pipeline,
            });
            rest = r;
            break;
        }

        // We also check for newlines here if they are not picked up by parse_connector
        // But parse_connector should handle them now.

        let (after_conn, conn) = match parse_connector(r) {
            Ok(v) => v,
            Err(_) => {
                entries.push(CommandEntry {
                    connector: current_connector,
                    pipeline: current_pipeline,
                });
                rest = r;
                break;
            }
        };

        if conn == Connector::Amp {
            current_pipeline.background = true;
            entries.push(CommandEntry {
                connector: current_connector,
                pipeline: current_pipeline,
            });
            rest = after_conn;

            let (r2, _) = multispace0(rest)?;
            if r2.is_empty() || r2.starts_with('}') {
                rest = r2;
                break;
            }

            match parse_pipeline_expr(r2) {
                Ok((after_next, next_pipe)) => {
                    current_pipeline = next_pipe;
                    current_connector = None;
                    rest = after_next;
                    continue;
                }
                Err(_) => {
                    rest = r2;
                    break;
                }
            }
        }

        entries.push(CommandEntry {
            connector: current_connector,
            pipeline: current_pipeline,
        });

        match parse_pipeline_expr(after_conn) {
            Ok((after_next, next_pipe)) => {
                current_pipeline = next_pipe;
                current_connector = Some(conn);
                rest = after_next;
            }
            Err(_) => {
                rest = after_conn;
                break;
            }
        }
    }

    Ok((rest, entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_node(input: &str) -> CommandNode {
        let (rest, node) = parse_command_node(input).expect("parse command");
        assert!(rest.trim().is_empty(), "unexpected remainder: {rest:?}");
        node
    }

    fn parse_prefix(input: &str) -> (&str, CommandNode) {
        parse_command_node(input).expect("parse command")
    }

    #[test]
    fn break_and_continue_require_a_word_boundary() {
        assert!(matches!(parse_node("break"), CommandNode::Break));
        assert!(matches!(parse_node("continue"), CommandNode::Continue));
        assert!(matches!(parse_prefix("break;").1, CommandNode::Break));

        match parse_node("breakfast") {
            CommandNode::Simple(cmd) => {
                assert_eq!(
                    cmd.name.as_ref().map(|name| name.value.as_str()),
                    Some("breakfast")
                )
            }
            _ => panic!("expected a simple command"),
        }
        match parse_node("continue.sh") {
            CommandNode::Simple(cmd) => assert_eq!(
                cmd.name.as_ref().map(|name| name.value.as_str()),
                Some("continue.sh")
            ),
            _ => panic!("expected a simple command"),
        }
    }
}
