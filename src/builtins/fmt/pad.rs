use crate::builtins::fmt::util::{self, Align, FmtError};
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
        util::pad_text(input, width, options.align, &options.fill)
    })?;
    Ok(0)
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
        assert_eq!(
            util::pad_text("abc", 6, Align::Left, " ").unwrap(),
            "abc   "
        );
        assert_eq!(
            util::pad_text("日本", 6, Align::Left, " ").unwrap(),
            "日本  "
        );
        assert_eq!(
            util::pad_text("e\u{301}", 3, Align::Left, " ").unwrap(),
            "e\u{301}  "
        );
    }

    #[test]
    fn alignment_places_padding_on_the_requested_side() {
        assert_eq!(
            util::pad_text("abc", 6, Align::Right, " ").unwrap(),
            "   abc"
        );
        assert_eq!(
            util::pad_text("abc", 7, Align::Center, " ").unwrap(),
            "  abc  "
        );
        assert_eq!(
            util::pad_text("abc", 6, Align::Center, " ").unwrap(),
            " abc  "
        );
    }

    #[test]
    fn wide_inputs_are_not_truncated() {
        assert_eq!(
            util::pad_text("abcdef", 3, Align::Left, " ").unwrap(),
            "abcdef"
        );
        assert_eq!(util::pad_text("日本", 3, Align::Left, " ").unwrap(), "日本");
    }

    #[test]
    fn oversized_padded_output_is_rejected_before_formatting() {
        let fill = format!("a{}", "\u{301}".repeat(100));
        let error = util::pad_text("x", util::MAX_WIDTH, Align::Left, &fill).unwrap_err();
        assert_eq!(error.code, 2);

        let error = util::pad_text("x", usize::MAX, Align::Left, "é").unwrap_err();
        assert_eq!(error.code, 2);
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
