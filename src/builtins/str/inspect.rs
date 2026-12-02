use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO_LEN: CommandInfo = CommandInfo {
    name: "str.len",
    description: "Count characters in strings.",
    usage: "str.len [STRING...]\n\nPrint the number of UTF-8 characters in each input, one number per\nline. With no STRING, read standard input line by line.",
    run: run_len,
};

pub const COMMAND_INFO_STARTS: CommandInfo = CommandInfo {
    name: "str.starts",
    description: "Test whether strings start with a prefix.",
    usage: "str.starts [-i] PREFIX [STRING...]\n\nPrint nothing. Exit 0 when any input starts with PREFIX, 1 when none\ndoes, and 2 on error. With no STRING, read standard input line by\nline.\n\nOptions:\n  -i, --ignore-case  Match case-insensitively",
    run: run_starts,
};

pub const COMMAND_INFO_ENDS: CommandInfo = CommandInfo {
    name: "str.ends",
    description: "Test whether strings end with a suffix.",
    usage: "str.ends [-i] SUFFIX [STRING...]\n\nPrint nothing. Exit 0 when any input ends with SUFFIX, 1 when none\ndoes, and 2 on error. With no STRING, read standard input line by\nline.\n\nOptions:\n  -i, --ignore-case  Match case-insensitively",
    run: run_ends,
};

pub const COMMAND_INFO_CONTAINS: CommandInfo = CommandInfo {
    name: "str.contains",
    description: "Test whether strings contain a substring.",
    usage: "str.contains [-i] NEEDLE [STRING...]\n\nPrint nothing. Exit 0 when any input contains NEEDLE, 1 when none\ndoes, and 2 on error. With no STRING, read standard input line by\nline.\n\nOptions:\n  -i, --ignore-case  Match case-insensitively",
    run: run_contains,
};

#[derive(Clone, Copy)]
enum Kind {
    Starts,
    Ends,
    Contains,
}

pub fn run_len(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO_LEN.name, length(args))
}

pub fn run_starts(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(
        COMMAND_INFO_STARTS.name,
        predicate(Kind::Starts, "PREFIX", args),
    )
}

pub fn run_ends(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(
        COMMAND_INFO_ENDS.name,
        predicate(Kind::Ends, "SUFFIX", args),
    )
}

pub fn run_contains(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(
        COMMAND_INFO_CONTAINS.name,
        predicate(Kind::Contains, "NEEDLE", args),
    )
}

fn length(args: &[String]) -> util::Outcome {
    let operands = operands(args)?;
    util::map_inputs(&operands, |input| Ok(input.chars().count().to_string()))?;
    Ok(0)
}

fn predicate(kind: Kind, missing: &str, args: &[String]) -> util::Outcome {
    let (ignore_case, rest) = parse_predicate_options(args)?;
    let Some(needle) = rest.first() else {
        return Err(StrError::usage(format!("missing {}", missing)));
    };
    let expression = match kind {
        Kind::Starts => format!("^{}", regex::escape(needle)),
        Kind::Ends => format!("{}\\z", regex::escape(needle)),
        Kind::Contains => regex::escape(needle),
    };
    let matcher = util::compile(&expression, ignore_case)?;

    let mut found = false;
    util::for_each_input_early(&rest[1..], |input| {
        if matcher.is_match(input) {
            found = true;
            Ok(false)
        } else {
            Ok(true)
        }
    })?;
    Ok(if found { 0 } else { 1 })
}

fn operands(args: &[String]) -> Result<Vec<String>, StrError> {
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;
    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(StrError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }
    Ok(positionals)
}

fn parse_predicate_options(args: &[String]) -> Result<(bool, Vec<String>), StrError> {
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
    fn lengths_count_characters() {
        let lengths: Vec<usize> = ["", "abc", "héllo", "日本"]
            .iter()
            .map(|input| input.chars().count())
            .collect();
        assert_eq!(lengths, vec![0, 3, 5, 2]);
    }

    #[test]
    fn starts_checks_the_prefix() {
        assert_eq!(
            predicate(Kind::Starts, "PREFIX", &args(&["pre", "prelude"])).unwrap(),
            0
        );
        assert_eq!(
            predicate(Kind::Starts, "PREFIX", &args(&["pre", "lude"])).unwrap(),
            1
        );
    }

    #[test]
    fn ends_checks_the_suffix() {
        assert_eq!(
            predicate(Kind::Ends, "SUFFIX", &args(&["ing", "testing"])).unwrap(),
            0
        );
        assert_eq!(
            predicate(Kind::Ends, "SUFFIX", &args(&["ing", "tested"])).unwrap(),
            1
        );
    }

    #[test]
    fn contains_checks_any_input() {
        assert_eq!(
            predicate(Kind::Contains, "NEEDLE", &args(&["ell", "hello"])).unwrap(),
            0
        );
        assert_eq!(
            predicate(Kind::Contains, "NEEDLE", &args(&["zzz", "hello"])).unwrap(),
            1
        );
    }

    #[test]
    fn predicates_ignore_case_on_request() {
        assert_eq!(
            predicate(Kind::Starts, "PREFIX", &args(&["-i", "HELLO", "hello"])).unwrap(),
            0
        );
        assert_eq!(
            predicate(Kind::Contains, "NEEDLE", &args(&["HELLO", "hello"])).unwrap(),
            1
        );
    }

    #[test]
    fn missing_operands_are_usage_errors() {
        assert_eq!(
            predicate(Kind::Starts, "PREFIX", &args(&[]))
                .unwrap_err()
                .code,
            2
        );
        assert_eq!(length(&args(&["--bogus"])).unwrap_err().code, 2);
    }
}
