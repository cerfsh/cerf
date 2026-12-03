use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};
use regex::{Captures, Regex};
use std::io::{self, Write};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "str.replace",
    description: "Replace occurrences of a substring or pattern.",
    usage: "str.replace [-i] [-r] [--first] PATTERN REPLACEMENT [STRING...]\n\nReplace every occurrence of PATTERN with REPLACEMENT in each input.\nWith no STRING, read standard input line by line. Matching is literal\nunless --regex is given; only then are `$1` style groups expanded.\n\nOptions:\n  -i, --ignore-case  Match case-insensitively\n  -r, --regex        Treat PATTERN and REPLACEMENT as regular expressions\n      --first        Replace only the first occurrence",
    run: runner,
};

#[derive(Default)]
struct Options {
    ignore_case: bool,
    regex: bool,
    first: bool,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, replace(args))
}

fn replace(args: &[String]) -> util::Outcome {
    let (options, rest) = parse_options(args)?;
    let Some(pattern) = rest.first() else {
        return Err(StrError::usage("missing PATTERN"));
    };
    let Some(replacement) = rest.get(1) else {
        return Err(StrError::usage("missing REPLACEMENT"));
    };
    let expression = if options.regex {
        pattern.clone()
    } else {
        regex::escape(pattern)
    };
    let matcher = util::compile(&expression, options.ignore_case)?;

    let mut sink = util::LineSink::new();
    util::for_each_input(&rest[2..], |input| {
        sink.write_line(|out| write_replaced(input, &matcher, replacement, &options, out))?;
        Ok(true)
    })?;
    sink.finish()?;
    Ok(0)
}

fn write_replaced(
    input: &str,
    matcher: &Regex,
    replacement: &str,
    options: &Options,
    out: &mut impl Write,
) -> io::Result<()> {
    let limit = if options.first { 1 } else { usize::MAX };
    let mut end = 0;
    if options.regex && replacement.contains('$') {
        for captures in matcher.captures_iter(input).take(limit) {
            let matched = captures.get(0).expect("capture 0 is the whole match");
            out.write_all(&input.as_bytes()[end..matched.start()])?;
            write_expansion(replacement, &captures, out)?;
            end = matched.end();
        }
    } else {
        for matched in matcher.find_iter(input).take(limit) {
            out.write_all(&input.as_bytes()[end..matched.start()])?;
            out.write_all(replacement.as_bytes())?;
            end = matched.end();
        }
    }
    out.write_all(&input.as_bytes()[end..])
}

/// Use the same replacement syntax as `Captures::expand`, writing each capture
/// directly so even a single match cannot build an unbounded expansion.
fn write_expansion(
    mut replacement: &str,
    captures: &Captures<'_>,
    out: &mut impl Write,
) -> io::Result<()> {
    while let Some((literal, after_dollar)) = replacement.split_once('$') {
        out.write_all(literal.as_bytes())?;
        if let Some(rest) = after_dollar.strip_prefix('$') {
            out.write_all(b"$")?;
            replacement = rest;
        } else if let Some((reference, rest)) = capture_reference(after_dollar) {
            let matched = match reference.parse::<usize>() {
                Ok(index) => captures.get(index),
                Err(_) => captures.name(reference),
            };
            if let Some(matched) = matched {
                out.write_all(matched.as_str().as_bytes())?;
            }
            replacement = rest;
        } else {
            out.write_all(b"$")?;
            replacement = after_dollar;
        }
    }
    out.write_all(replacement.as_bytes())
}

fn capture_reference(after_dollar: &str) -> Option<(&str, &str)> {
    if let Some(braced) = after_dollar.strip_prefix('{') {
        return braced.split_once('}');
    }
    let length = after_dollar
        .bytes()
        .take_while(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
        .count();
    (length != 0).then(|| after_dollar.split_at(length))
}

fn parse_options(args: &[String]) -> Result<(Options, Vec<String>), StrError> {
    let mut options = Options::default();
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;

    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && matches!(argument, "-i" | "--ignore-case") {
            options.ignore_case = true;
        } else if parse_options && matches!(argument, "-r" | "--regex") {
            options.regex = true;
        } else if parse_options && argument == "--first" {
            options.first = true;
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(StrError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    Ok((options, positionals))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn run(arguments: &[&str], input: &str) -> String {
        let arguments = args(arguments);
        let (options, rest) = parse_options(&arguments).unwrap();
        let expression = if options.regex {
            rest[0].clone()
        } else {
            regex::escape(&rest[0])
        };
        let matcher = util::compile(&expression, options.ignore_case).unwrap();
        let mut output = Vec::new();
        write_replaced(input, &matcher, &rest[1], &options, &mut output).unwrap();
        String::from_utf8(output).unwrap()
    }

    #[test]
    fn replaces_literally_by_default() {
        assert_eq!(run(&["an", "X"], "banana"), "bXXa");
    }

    #[test]
    fn literal_replacements_do_not_expand_groups() {
        assert_eq!(run(&["x", "$1"], "x"), "$1");
    }

    #[test]
    fn replaces_regex_matches_and_groups() {
        assert_eq!(
            run(&["-r", "(\\w+)@(\\w+)", "$2:$1"], "user@host"),
            "host:user"
        );
    }

    #[test]
    fn streams_regex_expansion_with_the_same_capture_syntax() {
        let pattern = r"(?<letter>é)(x)?";
        let replacement = "${letter}x/$2/$1x/${+01}/$$/${}/$-/${unclosed$1";
        let input = "préx é!";
        let matcher = Regex::new(pattern).unwrap();
        assert_eq!(
            run(&["-r", pattern, replacement], input),
            matcher.replace_all(input, replacement)
        );
    }

    #[test]
    fn empty_matches_respect_unicode_boundaries() {
        assert_eq!(run(&["", "-"], "é"), "-é-");
        assert_eq!(run(&["-r", "", "$0."], "é"), ".é.");
    }

    #[test]
    fn ignores_case_on_request() {
        assert_eq!(run(&["-i", "A", "x"], "banana"), "bxnxnx");
    }

    #[test]
    fn first_stops_after_one_replacement() {
        assert_eq!(run(&["--first", "an", "X"], "banana"), "bXana");
    }

    #[test]
    fn missing_arguments_are_usage_errors() {
        assert_eq!(replace(&args(&["a"])).unwrap_err().code, 2);
        assert_eq!(replace(&args(&[])).unwrap_err().code, 2);
    }
}
