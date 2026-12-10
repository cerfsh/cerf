use crate::builtins::fmt::util::{self, FmtError};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.duration",
    description: "Format durations in human-readable units.",
    usage: "fmt.duration [-m|--milliseconds] [--clock | --long] [DURATION...]\n\nFormat each duration as human-readable units. Input is seconds by\ndefault, or integer milliseconds with --milliseconds. The default\noutput uses short units such as 1h 2m 5s; --long spells the units out\nand --clock uses HH:MM:SS with optional milliseconds. With no\nDURATION, read standard input line by line.\n\nOptions:\n  -m, --milliseconds  Interpret input as milliseconds\n  -c, --clock         Print HH:MM:SS[.mmm]\n  -l, --long          Print long unit names",
    run: runner,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Output {
    Short,
    Long,
    Clock,
}

#[derive(Debug, Default)]
struct Options {
    milliseconds: bool,
    output: Option<Output>,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, duration(args))
}

fn duration(args: &[String]) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    let output = options.output.unwrap_or(Output::Short);
    util::map_inputs(&operands, |input| {
        let (negative, milliseconds) = if options.milliseconds {
            parse_milliseconds(input)?
        } else {
            parse_seconds(input)?
        };
        Ok(format_duration(negative, milliseconds, output))
    })?;
    Ok(0)
}

fn parse_milliseconds(input: &str) -> Result<(bool, u128), FmtError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(FmtError::usage(format!(
            "invalid duration in milliseconds: '{}'",
            input
        )));
    }

    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(FmtError::usage(format!(
            "invalid duration in milliseconds: '{}'",
            input
        )));
    }
    let magnitude: u128 = digits.parse().map_err(|_| {
        FmtError::usage(format!(
            "duration out of range in milliseconds: '{}'",
            input
        ))
    })?;
    Ok((negative && magnitude != 0, magnitude))
}

fn parse_seconds(input: &str) -> Result<(bool, u128), FmtError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(FmtError::usage(format!("invalid duration: '{}'", input)));
    }

    let (negative, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    let mut parts = unsigned.split('.');
    let integer_part = parts.next().unwrap_or("");
    let fraction_part = parts.next().unwrap_or("");
    if parts.next().is_some()
        || (integer_part.is_empty() && fraction_part.is_empty())
        || !integer_part.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction_part.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(FmtError::usage(format!("invalid duration: '{}'", input)));
    }

    let integer: u128 = if integer_part.is_empty() {
        0
    } else {
        integer_part
            .parse()
            .map_err(|_| FmtError::usage(format!("duration out of range: '{}'", input)))?
    };

    let mut fraction_ms = 0u128;
    for index in 0..3 {
        fraction_ms *= 10;
        if let Some(byte) = fraction_part.as_bytes().get(index) {
            fraction_ms += u128::from(byte - b'0');
        }
    }
    let mut integer_seconds = integer;
    if fraction_part
        .as_bytes()
        .get(3)
        .is_some_and(|byte| *byte >= b'5')
    {
        fraction_ms += 1;
        if fraction_ms == 1000 {
            fraction_ms = 0;
            integer_seconds = integer_seconds
                .checked_add(1)
                .ok_or_else(|| FmtError::usage(format!("duration out of range: '{}'", input)))?;
        }
    }

    let total = integer_seconds
        .checked_mul(1000)
        .and_then(|value| value.checked_add(fraction_ms))
        .ok_or_else(|| FmtError::usage(format!("duration out of range: '{}'", input)))?;
    Ok((negative && total != 0, total))
}

fn format_duration(negative: bool, total_ms: u128, output: Output) -> String {
    let days = total_ms / 86_400_000;
    let remainder = total_ms % 86_400_000;
    let hours = remainder / 3_600_000;
    let remainder = remainder % 3_600_000;
    let minutes = remainder / 60_000;
    let remainder = remainder % 60_000;
    let seconds = remainder / 1000;
    let milliseconds = remainder % 1000;

    let sign = if negative { "-" } else { "" };
    match output {
        Output::Short => {
            let mut parts = Vec::new();
            push_short(&mut parts, days, "d");
            push_short(&mut parts, hours, "h");
            push_short(&mut parts, minutes, "m");
            push_short(&mut parts, seconds, "s");
            push_short(&mut parts, milliseconds, "ms");
            if parts.is_empty() {
                parts.push("0s".to_string());
            }
            format!("{}{}", sign, parts.join(" "))
        }
        Output::Long => {
            let mut parts = Vec::new();
            push_long(&mut parts, days, "day", "days");
            push_long(&mut parts, hours, "hour", "hours");
            push_long(&mut parts, minutes, "minute", "minutes");
            push_long(&mut parts, seconds, "second", "seconds");
            push_long(&mut parts, milliseconds, "millisecond", "milliseconds");
            if parts.is_empty() {
                parts.push("0 seconds".to_string());
            }
            format!("{}{}", sign, parts.join(" "))
        }
        Output::Clock => {
            let total_hours = days * 24 + hours;
            let mut result = format!("{}{:02}:{:02}:{:02}", sign, total_hours, minutes, seconds);
            if milliseconds > 0 {
                result.push_str(&format!(".{:03}", milliseconds));
            }
            result
        }
    }
}

fn push_short(parts: &mut Vec<String>, value: u128, suffix: &str) {
    if value > 0 {
        parts.push(format!("{}{}", value, suffix));
    }
}

fn push_long(parts: &mut Vec<String>, value: u128, singular: &str, plural: &str) {
    if value > 0 {
        parts.push(format!(
            "{} {}",
            value,
            if value == 1 { singular } else { plural }
        ));
    }
}

fn parse_options(args: &[String]) -> Result<(Options, Vec<String>), FmtError> {
    let mut options = Options::default();
    let mut output = None;
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;

    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && matches!(argument, "-m" | "--milliseconds") {
            options.milliseconds = true;
        } else if parse_options && matches!(argument, "-c" | "--clock") {
            select_output(&mut output, Output::Clock)?;
        } else if parse_options && matches!(argument, "-l" | "--long") {
            select_output(&mut output, Output::Long)?;
        } else if parse_options
            && argument.starts_with('-')
            && argument != "-"
            && !util::is_decimal_like(argument)
        {
            return Err(FmtError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    options.output = output;
    Ok((options, positionals))
}

fn select_output(selected: &mut Option<Output>, output: Output) -> Result<(), FmtError> {
    match selected {
        Some(existing) if *existing != output => {
            Err(FmtError::usage("--clock and --long cannot be combined"))
        }
        Some(_) => Ok(()),
        None => {
            *selected = Some(output);
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn seconds(input: &str, output: Output) -> String {
        let (negative, milliseconds) = parse_seconds(input).unwrap();
        format_duration(negative, milliseconds, output)
    }

    fn millis(input: &str, output: Output) -> String {
        let (negative, milliseconds) = parse_milliseconds(input).unwrap();
        format_duration(negative, milliseconds, output)
    }

    #[test]
    fn short_output_skips_zero_components() {
        assert_eq!(seconds("3725", Output::Short), "1h 2m 5s");
        assert_eq!(seconds("90061", Output::Short), "1d 1h 1m 1s");
        assert_eq!(seconds("60", Output::Short), "1m");
        assert_eq!(seconds("0", Output::Short), "0s");
    }

    #[test]
    fn fractional_seconds_use_milliseconds() {
        assert_eq!(seconds("0.5", Output::Short), "500ms");
        assert_eq!(seconds("1.5", Output::Short), "1s 500ms");
        assert_eq!(seconds("1.2345", Output::Short), "1s 235ms");
        assert_eq!(seconds("1.0005", Output::Short), "1s 1ms");
    }

    #[test]
    fn milliseconds_input_is_supported() {
        assert_eq!(millis("1500", Output::Short), "1s 500ms");
        assert_eq!(millis("500", Output::Short), "500ms");
    }

    #[test]
    fn long_output_pluralizes_units() {
        assert_eq!(seconds("3725", Output::Long), "1 hour 2 minutes 5 seconds");
        assert_eq!(millis("1", Output::Long), "1 millisecond");
        assert_eq!(seconds("0", Output::Long), "0 seconds");
    }

    #[test]
    fn clock_output_folds_days_into_hours() {
        assert_eq!(seconds("3725", Output::Clock), "01:02:05");
        assert_eq!(seconds("90061", Output::Clock), "25:01:01");
        assert_eq!(millis("1500", Output::Clock), "00:00:01.500");
        assert_eq!(seconds("0", Output::Clock), "00:00:00");
    }

    #[test]
    fn negative_durations_are_formatted() {
        assert_eq!(seconds("-3725", Output::Short), "-1h 2m 5s");
        assert_eq!(seconds("-0.5", Output::Short), "-500ms");
        assert_eq!(seconds("-0", Output::Short), "0s");
    }

    #[test]
    fn options_conflict_and_signed_values_are_operands() {
        let (options, operands) = parse_options(&args(&["-m", "-1", "--", "-2"])).unwrap();
        assert!(options.milliseconds);
        assert_eq!(operands, vec!["-1".to_string(), "-2".to_string()]);

        let error = parse_options(&args(&["--clock", "--long", "1"])).unwrap_err();
        assert_eq!(error.code, 2);
    }

    #[test]
    fn invalid_durations_are_usage_errors() {
        for input in ["", ".", "-", "+", "1.2.3", "abc"] {
            assert_eq!(parse_seconds(input).unwrap_err().code, 2, "{input}");
        }
        for input in ["", "1.5", "abc"] {
            assert_eq!(parse_milliseconds(input).unwrap_err().code, 2, "{input}");
        }
    }
}
