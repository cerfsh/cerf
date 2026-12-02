use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};
use regex::Regex;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "str.count",
    description: "Count occurrences of a substring or pattern.",
    usage: "str.count [-i] [-r] PATTERN [STRING...]\n\nPrint how many times PATTERN occurs in each input. With no STRING,\nread standard input line by line. Matching is literal unless --regex\nis given.\n\nOptions:\n  -i, --ignore-case  Match case-insensitively\n  -r, --regex        Treat PATTERN as a regular expression",
    run: runner,
};

#[derive(Default)]
struct Options {
    ignore_case: bool,
    regex: bool,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, count(args))
}

fn count(args: &[String]) -> util::Outcome {
    let (options, rest) = parse_options(args)?;
    let Some(pattern) = rest.first() else {
        return Err(StrError::usage("missing PATTERN"));
    };
    let expression = if options.regex {
        pattern.clone()
    } else {
        regex::escape(pattern)
    };
    let matcher = util::compile(&expression, options.ignore_case)?;

    let inputs = util::read_inputs(&rest[1..])?;
    let counts = counts(&inputs, &matcher);
    util::write_lines(counts.iter().map(usize::to_string))?;
    Ok(0)
}

fn counts(inputs: &[String], matcher: &Regex) -> Vec<usize> {
    inputs
        .iter()
        .map(|input| matcher.find_iter(input).count())
        .collect()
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

    #[test]
    fn counts_literal_occurrences() {
        let arguments = args(&["an", "banana"]);
        let (_, rest) = parse_options(&arguments).unwrap();
        let matcher = util::compile(&regex::escape(rest[0].as_str()), false).unwrap();
        assert_eq!(counts(&rest[1..], &matcher), vec![2]);
    }

    #[test]
    fn counts_regular_expression_matches() {
        let matcher = util::compile("[0-9]+", false).unwrap();
        assert_eq!(counts(&["a1b22c333".to_string()], &matcher), vec![3]);
    }

    #[test]
    fn counts_ignore_case_on_request() {
        let matcher = util::compile(&regex::escape("A"), true).unwrap();
        assert_eq!(counts(&["banana".to_string()], &matcher), vec![3]);
    }

    #[test]
    fn missing_pattern_is_a_usage_error() {
        let error = count(&args(&[])).unwrap_err();
        assert_eq!(error.code, 2);
    }
}
