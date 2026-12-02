use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};
use regex::Regex;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "str.split",
    description: "Split strings by a separator.",
    usage: "str.split [-i] [-r] [-n LIMIT] SEP [STRING...]\n\nPrint one item per line after splitting each input on SEP. An empty\nliteral SEP splits into characters. With no STRING, read standard\ninput line by line.\n\nOptions:\n  -i, --ignore-case  Match a literal SEP case-insensitively\n  -r, --regex        Treat SEP as a regular expression\n  -n, --limit LIMIT  Produce at most LIMIT items per input",
    run: runner,
};

#[derive(Default)]
struct Options {
    ignore_case: bool,
    regex: bool,
    limit: Option<usize>,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, split(args))
}

fn split(args: &[String]) -> util::Outcome {
    let (options, rest) = parse_options(args)?;
    let Some(separator) = rest.first() else {
        return Err(StrError::usage("missing SEP"));
    };
    if separator.is_empty() {
        if options.regex {
            return Err(StrError::usage("empty SEP cannot be a regular expression"));
        }
        if options.limit.is_some() {
            return Err(StrError::usage("empty SEP cannot be combined with --limit"));
        }
    }
    if options.limit == Some(0) {
        return Err(StrError::usage("--limit must be greater than zero"));
    }

    let matcher = if separator.is_empty() {
        None
    } else {
        let expression = if options.regex {
            separator.clone()
        } else {
            regex::escape(separator)
        };
        Some(util::compile(&expression, options.ignore_case)?)
    };

    let inputs = util::read_inputs(&rest[1..])?;
    let items = split_inputs(&inputs, matcher.as_ref(), options.limit);
    util::write_lines(&items)?;
    Ok(0)
}

fn split_inputs(inputs: &[String], matcher: Option<&Regex>, limit: Option<usize>) -> Vec<String> {
    let mut items = Vec::new();
    for input in inputs {
        match matcher {
            None => items.extend(input.chars().map(String::from)),
            Some(matcher) => match limit {
                Some(limit) => items.extend(matcher.splitn(input, limit).map(str::to_string)),
                None => items.extend(matcher.split(input).map(str::to_string)),
            },
        }
    }
    items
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
        } else if parse_options && matches!(argument, "-n" | "--limit") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(StrError::usage("--limit requires a value"));
            };
            options.limit = Some(
                value
                    .parse()
                    .map_err(|_| StrError::usage(format!("invalid limit: {}", value)))?,
            );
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

    #[test]
    fn splits_on_a_literal_separator() {
        let matcher = util::compile(",", false).unwrap();
        assert_eq!(
            split_inputs(&["a,b,c".to_string()], Some(&matcher), None),
            vec!["a", "b", "c"]
        );
    }

    #[test]
    fn keeps_empty_fields() {
        let matcher = util::compile(",", false).unwrap();
        assert_eq!(
            split_inputs(&["a,,b,".to_string()], Some(&matcher), None),
            vec!["a", "", "b", ""]
        );
    }

    #[test]
    fn limits_the_number_of_items() {
        let matcher = util::compile(",", false).unwrap();
        assert_eq!(
            split_inputs(&["a,b,c".to_string()], Some(&matcher), Some(2)),
            vec!["a", "b,c"]
        );
    }

    #[test]
    fn empty_separator_splits_into_characters() {
        assert_eq!(
            split_inputs(&["héllo".to_string()], None, None),
            vec!["h", "é", "l", "l", "o"]
        );
    }

    #[test]
    fn regex_separators_match_patterns() {
        let matcher = util::compile("[0-9]+", false).unwrap();
        assert_eq!(
            split_inputs(&["a1b22c".to_string()], Some(&matcher), None),
            vec!["a", "b", "c"]
        );
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn zero_limit_is_a_usage_error() {
        let error = split(&args(&["-n", "0", ","])).unwrap_err();
        assert_eq!(error.code, 2);
    }

    #[test]
    fn empty_separator_cannot_be_limited() {
        let error = split(&args(&["-n", "2", ""])).unwrap_err();
        assert_eq!(error.code, 2);
    }
}
