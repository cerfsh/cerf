use crate::builtins::fmt::util::{self, FmtError};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.truncate",
    description: "Truncate strings to a fixed display width.",
    usage: "fmt.truncate -w WIDTH [-e TEXT] [STRING...]\n\nCut each input down to WIDTH terminal columns without splitting a\ngrapheme. With --ellipsis, TEXT is appended inside the width budget.\nInputs that already fit are left unchanged. With no STRING, read\nstandard input line by line.\n\nOptions:\n  -w, --width WIDTH   Maximum display width\n  -e, --ellipsis TEXT Text appended when input is truncated",
    run: runner,
};

struct Options {
    width: Option<usize>,
    ellipsis: String,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, truncate(args))
}

fn truncate(args: &[String]) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    let Some(width) = options.width else {
        return Err(FmtError::usage("missing -w/--width"));
    };
    util::map_inputs(&operands, |input| {
        Ok(truncate_input(input, width, &options.ellipsis))
    })?;
    Ok(0)
}

fn truncate_input(input: &str, width: usize, ellipsis: &str) -> String {
    if util::display_width(input) <= width {
        return input.to_string();
    }
    if width == 0 {
        return String::new();
    }
    if ellipsis.is_empty() {
        return util::take_width(input, width).to_string();
    }

    let ellipsis_width = util::display_width(ellipsis);
    if ellipsis_width >= width {
        return util::take_width(ellipsis, width).to_string();
    }

    let mut result = util::take_width(input, width - ellipsis_width).to_string();
    result.push_str(ellipsis);
    result
}

fn parse_options(args: &[String]) -> Result<(Options, Vec<String>), FmtError> {
    let mut options = Options {
        width: None,
        ellipsis: String::new(),
    };
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;

    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && matches!(argument, "-w" | "--width") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--width requires a value"));
            };
            options.width = Some(util::parse_width(value, "--width")?);
        } else if parse_options && matches!(argument, "-e" | "--ellipsis") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--ellipsis requires a value"));
            };
            options.ellipsis = value.clone();
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(FmtError::usage(format!("unknown option: {}", argument)));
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
    fn inputs_that_fit_are_unchanged() {
        assert_eq!(truncate_input("abc", 5, ""), "abc");
        assert_eq!(truncate_input("abc", 3, "…"), "abc");
    }

    #[test]
    fn truncation_reserves_space_for_the_ellipsis() {
        assert_eq!(truncate_input("hello world", 5, ""), "hello");
        assert_eq!(truncate_input("hello world", 5, "…"), "hell…");
        assert_eq!(truncate_input("hello world", 2, "..."), "..");
        assert_eq!(truncate_input("hello", 1, "…"), "…");
    }

    #[test]
    fn truncation_counts_display_columns() {
        assert_eq!(truncate_input("日本語", 4, ""), "日本");
        assert_eq!(truncate_input("日本語", 5, "…"), "日本…");
        assert_eq!(truncate_input("e\u{301}xy", 1, ""), "e\u{301}");
    }

    #[test]
    fn zero_width_produces_an_empty_string() {
        assert_eq!(truncate_input("abc", 0, ""), "");
        assert_eq!(truncate_input("abc", 0, "…"), "");
    }

    #[test]
    fn width_and_ellipsis_are_parsed() {
        let arguments = args(&["-w", "8", "--ellipsis", "...", "abcdef"]);
        let (options, operands) = parse_options(&arguments).unwrap();
        assert_eq!(options.width, Some(8));
        assert_eq!(options.ellipsis, "...");
        assert_eq!(operands, vec!["abcdef".to_string()]);
    }

    #[test]
    fn missing_width_is_a_usage_error() {
        assert_eq!(truncate(&args(&["abc"])).unwrap_err().code, 2);
        assert_eq!(
            truncate(&args(&["-w", "5", "--bogus", "abc"]))
                .unwrap_err()
                .code,
            2
        );
    }
}
