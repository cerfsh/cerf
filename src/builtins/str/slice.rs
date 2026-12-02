use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "str.slice",
    description: "Extract a substring by character index.",
    usage: "str.slice [-n LENGTH] START [STRING...]\n\nPrint LENGTH characters starting at character index START, counting from\nzero. A negative START counts from the end; LENGTH defaults to the rest\nof the string. With no STRING, read standard input line by line.\n\nOptions:\n  -n, --length LENGTH  Number of characters to keep",
    run: runner,
};

#[derive(Default, Debug)]
struct Options {
    length: Option<usize>,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, slice(args))
}

fn slice(args: &[String]) -> util::Outcome {
    let (options, start, operands) = parse_args(args)?;
    let inputs = util::read_inputs(&operands)?;
    let outputs = inputs
        .iter()
        .map(|input| substring(input, start, options.length));
    util::write_lines(outputs)?;
    Ok(0)
}

fn substring(input: &str, start: isize, length: Option<usize>) -> String {
    let characters: Vec<char> = input.chars().collect();
    let total = characters.len() as isize;
    let begin = if start < 0 {
        (total + start).max(0)
    } else {
        start.min(total)
    } as usize;
    let end = match length {
        Some(length) => begin.saturating_add(length).min(characters.len()),
        None => characters.len(),
    };
    characters[begin..end].iter().collect()
}

fn parse_args(args: &[String]) -> Result<(Options, isize, Vec<String>), StrError> {
    let mut options = Options::default();
    let mut start = None;
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;

    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && matches!(argument, "-n" | "--length") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(StrError::usage("--length requires a value"));
            };
            options.length = Some(
                value
                    .parse()
                    .map_err(|_| StrError::usage(format!("invalid length: {}", value)))?,
            );
        } else if parse_options
            && argument.starts_with('-')
            && argument != "-"
            && !util::is_signed_integer(argument)
        {
            return Err(StrError::usage(format!("unknown option: {}", argument)));
        } else if start.is_none() {
            start = Some(
                argument
                    .parse()
                    .map_err(|_| StrError::usage(format!("invalid start: {}", argument)))?,
            );
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    let Some(start) = start else {
        return Err(StrError::usage("missing START"));
    };
    Ok((options, start, positionals))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slices_from_the_start() {
        assert_eq!(substring("abcdef", 1, Some(3)), "bcd");
        assert_eq!(substring("abcdef", 0, None), "abcdef");
    }

    #[test]
    fn negative_start_counts_from_the_end() {
        assert_eq!(substring("abcdef", -2, None), "ef");
        assert_eq!(substring("abcdef", -100, None), "abcdef");
    }

    #[test]
    fn out_of_range_slices_are_clamped() {
        assert_eq!(substring("abc", 10, None), "");
        assert_eq!(substring("abc", 1, Some(100)), "bc");
        assert_eq!(substring("abc", 1, Some(0)), "");
    }

    #[test]
    fn indexes_count_characters_not_bytes() {
        assert_eq!(substring("héllo", 1, Some(1)), "é");
        assert_eq!(substring("日本", -1, None), "本");
    }

    #[test]
    fn start_and_length_are_parsed() {
        let arguments = args(&["-n", "2", "-1", "abc"]);
        let (options, start, operands) = parse_args(&arguments).unwrap();
        assert_eq!(options.length, Some(2));
        assert_eq!(start, -1);
        assert_eq!(operands, vec!["abc".to_string()]);
    }

    #[test]
    fn missing_start_is_a_usage_error() {
        let arguments = args(&[]);
        assert_eq!(parse_args(&arguments).unwrap_err().code, 2);
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }
}
