use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};
use regex::Regex;

pub const COMMAND_INFO_SEARCH: CommandInfo = CommandInfo {
    name: "str.search",
    description: "Search strings for a literal substring.",
    usage: "str.search [-i] NEEDLE [STRING...]\n\nPrint each input containing NEEDLE. With no STRING, read standard\ninput line by line. Exits 0 when something matched, 1 when nothing\ndid, and 2 on error.\n\nOptions:\n  -i, --ignore-case  Match case-insensitively",
    run: run_search,
};

pub const COMMAND_INFO_MATCH: CommandInfo = CommandInfo {
    name: "str.match",
    description: "Match strings against a regular expression.",
    usage: "str.match [-i] REGEX [STRING...]\n\nPrint each input matching REGEX. With no STRING, read standard input\nline by line. Exits 0 when something matched, 1 when nothing did,\nand 2 on error.\n\nOptions:\n  -i, --ignore-case  Match case-insensitively",
    run: run_match,
};

pub fn run_search(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO_SEARCH.name, search(args))
}

pub fn run_match(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO_MATCH.name, match_regex(args))
}

fn search(args: &[String]) -> util::Outcome {
    let (ignore_case, rest) = parse_options(args)?;
    let Some(needle) = rest.first() else {
        return Err(StrError::usage("missing NEEDLE"));
    };
    let matcher = util::compile(&regex::escape(needle), ignore_case)?;
    filter_inputs(&rest[1..], &matcher)
}

fn match_regex(args: &[String]) -> util::Outcome {
    let (ignore_case, rest) = parse_options(args)?;
    let Some(pattern) = rest.first() else {
        return Err(StrError::usage("missing REGEX"));
    };
    let matcher = util::compile(pattern, ignore_case)?;
    filter_inputs(&rest[1..], &matcher)
}

fn filter_inputs(operands: &[String], matcher: &Regex) -> util::Outcome {
    let mut sink = util::LineSink::new();
    let mut matched = false;
    util::for_each_input(operands, |input| {
        if matcher.is_match(input) {
            matched = true;
            sink.line(input)?;
        }
        Ok(true)
    })?;
    sink.finish()?;
    Ok(if matched { 0 } else { 1 })
}

fn parse_options(args: &[String]) -> Result<(bool, Vec<String>), StrError> {
    let mut ignore_case = false;
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;

    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && matches!(argument, "-i" | "--ignore-case") {
            ignore_case = true;
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(StrError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    Ok((ignore_case, positionals))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn search_is_literal() {
        let outcome = search(&args(&[".*", "a.*b", "axb"]));
        assert_eq!(outcome.unwrap(), 0);
    }

    #[test]
    fn match_uses_regular_expressions() {
        let outcome = match_regex(&args(&["^a.+b$", "axb", "bxa"]));
        assert_eq!(outcome.unwrap(), 0);
    }

    #[test]
    fn case_insensitive_matching_is_optional() {
        assert_eq!(search(&args(&["-i", "HELLO", "hello"])).unwrap(), 0);
        assert_eq!(search(&args(&["HELLO", "hello"])).unwrap(), 1);
    }

    #[test]
    fn missing_pattern_is_a_usage_error() {
        let error = search(&args(&[])).unwrap_err();
        assert_eq!(error.code, 2);
    }

    #[test]
    fn invalid_regex_is_a_usage_error() {
        let error = match_regex(&args(&["(", "x"])).unwrap_err();
        assert_eq!(error.code, 2);
    }
}
