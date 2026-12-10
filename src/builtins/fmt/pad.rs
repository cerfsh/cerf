use crate::builtins::fmt::util::{self, FmtError};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.pad",
    description: "Pad strings to a fixed display width.",
    usage: "fmt.pad -w WIDTH [--align left|right|center] [--char CHAR] [STRING...]\n\nPad each input with CHAR (a space by default) until it occupies WIDTH\nterminal columns. Text is left-aligned by default; --align selects\nleft, right, or center alignment. Inputs already at least WIDTH wide\nare left unchanged. With no STRING, read standard input line by line.\n\nOptions:\n  -w, --width WIDTH       Target display width\n      --align ALIGNMENT   left (default), right, or center\n      --char CHAR         One single-column fill character",
    run: runner,
};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Align {
    #[default]
    Left,
    Right,
    Center,
}

impl Align {
    fn parse(value: &str) -> Result<Self, FmtError> {
        match value {
            "left" => Ok(Self::Left),
            "right" => Ok(Self::Right),
            "center" => Ok(Self::Center),
            _ => Err(FmtError::usage(format!("unknown alignment: {}", value))),
        }
    }
}

struct Options {
    width: Option<usize>,
    align: Align,
    fill: String,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, pad(args))
}

fn pad(args: &[String]) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    let Some(width) = options.width else {
        return Err(FmtError::usage("missing -w/--width"));
    };
    util::map_inputs(&operands, |input| {
        Ok(pad_input(input, width, options.align, &options.fill))
    })?;
    Ok(0)
}

fn pad_input(input: &str, width: usize, align: Align, fill: &str) -> String {
    let used = util::display_width(input);
    if used >= width {
        return input.to_string();
    }

    let padding = width - used;
    let (left, right) = match align {
        Align::Left => (0, padding),
        Align::Right => (padding, 0),
        Align::Center => (padding / 2, padding - padding / 2),
    };
    let mut result = String::with_capacity(input.len() + padding * fill.len());
    for _ in 0..left {
        result.push_str(fill);
    }
    result.push_str(input);
    for _ in 0..right {
        result.push_str(fill);
    }
    result
}

fn parse_options(args: &[String]) -> Result<(Options, Vec<String>), FmtError> {
    let mut options = Options {
        width: None,
        align: Align::Left,
        fill: " ".to_string(),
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
        } else if parse_options && argument == "--align" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--align requires a value"));
            };
            options.align = Align::parse(value)?;
        } else if parse_options && argument == "--char" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--char requires a value"));
            };
            validate_fill(value)?;
            options.fill = value.clone();
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(FmtError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    Ok((options, positionals))
}

fn validate_fill(value: &str) -> Result<(), FmtError> {
    let mut graphemes = value.graphemes(true);
    let Some(grapheme) = graphemes.next() else {
        return Err(FmtError::usage("--char requires one character"));
    };
    if graphemes.next().is_some() {
        return Err(FmtError::usage("--char requires one character"));
    }
    if grapheme.width() != 1 {
        return Err(FmtError::usage(
            "--char requires a character one column wide",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn padding_uses_display_width() {
        assert_eq!(pad_input("abc", 6, Align::Left, " "), "abc   ");
        assert_eq!(pad_input("日本", 6, Align::Left, " "), "日本  ");
        assert_eq!(pad_input("e\u{301}", 3, Align::Left, " "), "e\u{301}  ");
    }

    #[test]
    fn alignment_places_padding_on_the_requested_side() {
        assert_eq!(pad_input("abc", 6, Align::Right, " "), "   abc");
        assert_eq!(pad_input("abc", 7, Align::Center, " "), "  abc  ");
        assert_eq!(pad_input("abc", 6, Align::Center, " "), " abc  ");
    }

    #[test]
    fn wide_inputs_are_not_truncated() {
        assert_eq!(pad_input("abcdef", 3, Align::Left, " "), "abcdef");
        assert_eq!(pad_input("日本", 3, Align::Left, " "), "日本");
    }

    #[test]
    fn width_and_alignment_are_parsed() {
        let arguments = args(&["-w", "8", "--align", "right", "--char", ".", "x"]);
        let (options, operands) = parse_options(&arguments).unwrap();
        assert_eq!(options.width, Some(8));
        assert_eq!(options.align, Align::Right);
        assert_eq!(options.fill, ".");
        assert_eq!(operands, vec!["x".to_string()]);
    }

    #[test]
    fn invalid_options_are_usage_errors() {
        assert_eq!(pad(&args(&["x"])).unwrap_err().code, 2);
        assert_eq!(
            pad(&args(&["-w", "3", "--align", "up", "x"]))
                .unwrap_err()
                .code,
            2
        );
        assert_eq!(
            pad(&args(&["-w", "3", "--char", "日", "x"]))
                .unwrap_err()
                .code,
            2
        );
    }
}
