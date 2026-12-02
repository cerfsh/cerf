use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "str.trim",
    description: "Strip leading and trailing characters.",
    usage: "str.trim [--left | --right] [--chars CHARS] [STRING...]\n\nStrip whitespace, or the characters in CHARS, from each input. Both\nends are trimmed by default; --left and --right select a side. With no\nSTRING, read standard input line by line.\n\nOptions:\n      --left         Trim only the start\n      --right        Trim only the end\n      --chars CHARS  Characters to strip instead of whitespace",
    run: runner,
};

#[derive(Default)]
struct Options {
    left: bool,
    right: bool,
    chars: Option<String>,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, trim(args))
}

fn trim(args: &[String]) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    let inputs = util::read_inputs(&operands)?;
    let outputs = inputs.iter().map(|input| trim_input(input, &options));
    util::write_lines(outputs)?;
    Ok(0)
}

fn trim_input(input: &str, options: &Options) -> String {
    let mut result = input;
    if let Some(chars) = &options.chars {
        let characters: Vec<char> = chars.chars().collect();
        if options.left {
            result = result.trim_start_matches(|character| characters.contains(&character));
        }
        if options.right {
            result = result.trim_end_matches(|character| characters.contains(&character));
        }
    } else {
        if options.left {
            result = result.trim_start();
        }
        if options.right {
            result = result.trim_end();
        }
    }
    result.to_string()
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
        } else if parse_options && argument == "--left" {
            options.left = true;
        } else if parse_options && argument == "--right" {
            options.right = true;
        } else if parse_options && argument == "--chars" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(StrError::usage("--chars requires a value"));
            };
            options.chars = Some(value.clone());
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(StrError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    if !options.left && !options.right {
        options.left = true;
        options.right = true;
    }
    Ok((options, positionals))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn options(left: bool, right: bool, chars: Option<&str>) -> Options {
        Options {
            left,
            right,
            chars: chars.map(str::to_string),
        }
    }

    #[test]
    fn trims_whitespace_from_both_ends() {
        assert_eq!(
            trim_input("  hello \t", &options(true, true, None)),
            "hello"
        );
    }

    #[test]
    fn trims_one_side() {
        assert_eq!(
            trim_input("  hello  ", &options(true, false, None)),
            "hello  "
        );
        assert_eq!(
            trim_input("  hello  ", &options(false, true, None)),
            "  hello"
        );
    }

    #[test]
    fn trims_explicit_characters() {
        assert_eq!(trim_input("xxhixx", &options(true, true, Some("x"))), "hi");
        assert_eq!(
            trim_input("xyhixy", &options(true, false, Some("xy"))),
            "hixy"
        );
    }

    #[test]
    fn default_options_trim_both_sides() {
        let arguments = args(&["--chars", "x"]);
        let (parsed, operands) = parse_options(&arguments).unwrap();
        assert!(parsed.left && parsed.right);
        assert!(operands.is_empty());
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn missing_chars_value_is_a_usage_error() {
        assert_eq!(trim(&args(&["--chars"])).unwrap_err().code, 2);
    }
}
