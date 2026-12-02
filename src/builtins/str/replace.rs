use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};
use regex::{NoExpand, Regex};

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

    let inputs = util::read_inputs(&rest[2..])?;
    let outputs = transform(&inputs, &matcher, replacement, &options);
    util::write_lines(&outputs)?;
    Ok(0)
}

fn transform(
    inputs: &[String],
    matcher: &Regex,
    replacement: &str,
    options: &Options,
) -> Vec<String> {
    if options.regex {
        inputs
            .iter()
            .map(|input| {
                if options.first {
                    matcher.replace(input, replacement).into_owned()
                } else {
                    matcher.replace_all(input, replacement).into_owned()
                }
            })
            .collect()
    } else {
        inputs
            .iter()
            .map(|input| {
                let replacement = NoExpand(replacement);
                if options.first {
                    matcher.replace(input, replacement).into_owned()
                } else {
                    matcher.replace_all(input, replacement).into_owned()
                }
            })
            .collect()
    }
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
        transform(&[input.to_string()], &matcher, &rest[1], &options).remove(0)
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
