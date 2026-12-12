use crate::builtins::fmt::util::{self, FmtError};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.bytes",
    description: "Format byte counts with human-readable units.",
    usage: "fmt.bytes [-d DECIMALS] [-b|--binary | --si] [--iec] [--space] [BYTES...]\n\nFormat each byte count with a human-readable unit. The default base\nis 1024 with short suffixes (B, K, M, ...); --si uses base 1000 and\n--iec uses base 1024 with KiB/MiB suffixes. Scaled values default to\none decimal place and plain bytes to none. With no BYTES, read\nstandard input line by line.\n\nOptions:\n  -d, --decimals N  Fixed number of fraction digits\n  -b, --binary      Use base 1024 with short suffixes (default)\n      --si          Use base 1000 with SI suffixes\n      --iec         Use base 1024 with IEC suffixes\n      --space       Put a space before the suffix",
    run: runner,
};

const BINARY_SUFFIXES: [&str; 9] = ["B", "K", "M", "G", "T", "P", "E", "Z", "Y"];
const SI_SUFFIXES: [&str; 9] = ["B", "kB", "MB", "GB", "TB", "PB", "EB", "ZB", "YB"];
const IEC_SUFFIXES: [&str; 9] = ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB", "ZiB", "YiB"];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Binary,
    Si,
    Iec,
}

impl Style {
    fn base(self) -> u128 {
        match self {
            Self::Binary | Self::Iec => 1024,
            Self::Si => 1000,
        }
    }

    fn suffixes(self) -> &'static [&'static str; 9] {
        match self {
            Self::Binary => &BINARY_SUFFIXES,
            Self::Si => &SI_SUFFIXES,
            Self::Iec => &IEC_SUFFIXES,
        }
    }
}

#[derive(Debug)]
struct Options {
    decimals: Option<usize>,
    style: Style,
    space: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            decimals: None,
            style: Style::Binary,
            space: false,
        }
    }
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, bytes(args))
}

fn bytes(args: &[String]) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    util::map_inputs(&operands, |input| {
        let (negative, magnitude) = parse_bytes(input)?;
        Ok(format_bytes(magnitude, negative, &options))
    })?;
    Ok(0)
}

fn parse_bytes(input: &str) -> Result<(bool, u128), FmtError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(FmtError::usage(format!("invalid byte count: '{}'", input)));
    }

    let (negative, digits) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(FmtError::usage(format!("invalid byte count: '{}'", input)));
    }
    let magnitude: u128 = digits
        .parse()
        .map_err(|_| FmtError::usage(format!("byte count out of range: '{}'", input)))?;
    Ok((negative && magnitude != 0, magnitude))
}

fn format_bytes(magnitude: u128, negative: bool, options: &Options) -> String {
    let base = options.style.base();
    let suffixes = options.style.suffixes();

    let mut exponent = 0;
    let mut power = 1;
    while exponent + 1 < suffixes.len() && magnitude / power >= base {
        power *= base;
        exponent += 1;
    }

    let decimals = options
        .decimals
        .unwrap_or(if exponent == 0 { 0 } else { 1 });
    let (mut whole, mut fraction) = scaled_digits(magnitude, base.pow(exponent as u32), decimals);

    while whole >= base && exponent + 1 < suffixes.len() {
        exponent += 1;
        (whole, fraction) = scaled_digits(magnitude, base.pow(exponent as u32), decimals);
    }

    if options.decimals.is_none() {
        while fraction.last() == Some(&0) {
            fraction.pop();
        }
    }

    let mut result = String::new();
    if negative {
        result.push('-');
    }
    result.push_str(&whole.to_string());
    if !fraction.is_empty() {
        result.push('.');
        for digit in &fraction {
            result.push(char::from(b'0' + *digit));
        }
    }
    if options.space {
        result.push(' ');
    }
    result.push_str(suffixes[exponent]);
    result
}

/// Return the integer part and `decimals` fraction digits of
/// `magnitude / power`, rounded half away from zero.
fn scaled_digits(magnitude: u128, power: u128, decimals: usize) -> (u128, Vec<u8>) {
    let mut whole = magnitude / power;
    let mut remainder = magnitude % power;
    let mut fraction = Vec::with_capacity(decimals);
    for _ in 0..decimals {
        remainder *= 10;
        fraction.push((remainder / power) as u8);
        remainder %= power;
    }

    remainder *= 10;
    if remainder / power >= 5 {
        let mut index = fraction.len();
        loop {
            if index == 0 {
                whole += 1;
                break;
            }
            index -= 1;
            if fraction[index] == 9 {
                fraction[index] = 0;
            } else {
                fraction[index] += 1;
                break;
            }
        }
    }
    (whole, fraction)
}

fn parse_options(args: &[String]) -> Result<(Options, Vec<String>), FmtError> {
    let mut options = Options::default();
    let mut style = None;
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;

    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && matches!(argument, "-d" | "--decimals") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--decimals requires a value"));
            };
            options.decimals = Some(util::parse_bounded(
                value,
                "--decimals",
                util::MAX_BYTE_DECIMALS,
            )?);
        } else if parse_options && matches!(argument, "-b" | "--binary") {
            select_style(&mut style, Style::Binary)?;
        } else if parse_options && argument == "--si" {
            select_style(&mut style, Style::Si)?;
        } else if parse_options && argument == "--iec" {
            select_style(&mut style, Style::Iec)?;
        } else if parse_options && argument == "--space" {
            options.space = true;
        } else if parse_options
            && argument.starts_with('-')
            && argument != "-"
            && !util::is_integer_like(argument)
        {
            return Err(FmtError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    options.style = style.unwrap_or(Style::Binary);
    Ok((options, positionals))
}

fn select_style(selected: &mut Option<Style>, style: Style) -> Result<(), FmtError> {
    match selected {
        Some(existing) if *existing != style => {
            Err(FmtError::usage("conflicting unit style options"))
        }
        Some(_) => Ok(()),
        None => {
            *selected = Some(style);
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

    fn format(input: &str, options: &Options) -> String {
        let (negative, magnitude) = parse_bytes(input).unwrap();
        format_bytes(magnitude, negative, options)
    }

    #[test]
    fn binary_units_are_used_by_default() {
        let options = Options::default();
        assert_eq!(format("0", &options), "0B");
        assert_eq!(format("512", &options), "512B");
        assert_eq!(format("1024", &options), "1K");
        assert_eq!(format("1536", &options), "1.5K");
        assert_eq!(format("1048576", &options), "1M");
    }

    #[test]
    fn rounding_can_promote_to_the_next_unit() {
        assert_eq!(format("1048575", &Options::default()), "1M");
        assert_eq!(format("1126", &Options::default()), "1.1K");
    }

    #[test]
    fn si_and_iec_suffixes_are_available() {
        let si = Options {
            style: Style::Si,
            ..Options::default()
        };
        assert_eq!(format("1500", &si), "1.5kB");
        assert_eq!(format("1000", &si), "1kB");

        let iec = Options {
            style: Style::Iec,
            ..Options::default()
        };
        assert_eq!(format("1536", &iec), "1.5KiB");
        assert_eq!(format("1024", &iec), "1KiB");
    }

    #[test]
    fn precision_and_spacing_are_configurable() {
        let fixed = Options {
            decimals: Some(2),
            ..Options::default()
        };
        assert_eq!(format("1536", &fixed), "1.50K");
        assert_eq!(format("512", &fixed), "512.00B");

        let rounded = Options {
            decimals: Some(0),
            ..Options::default()
        };
        assert_eq!(format("1536", &rounded), "2K");

        let spaced = Options {
            space: true,
            ..Options::default()
        };
        assert_eq!(format("1024", &spaced), "1 K");
    }

    #[test]
    fn negative_counts_are_formatted() {
        let options = Options::default();
        assert_eq!(format("-1", &options), "-1B");
        assert_eq!(format("-0", &options), "0B");
    }

    #[test]
    fn signed_counts_are_operands_and_styles_conflict() {
        let (options, operands) = parse_options(&args(&["-1", "--", "-2"])).unwrap();
        assert_eq!(options.style, Style::Binary);
        assert_eq!(operands, vec!["-1".to_string(), "-2".to_string()]);

        let error = parse_options(&args(&["--si", "--iec", "1"])).unwrap_err();
        assert_eq!(error.code, 2);
    }

    #[test]
    fn invalid_counts_are_usage_errors() {
        for input in ["", "-", "+", "1.5", "1K", "abc"] {
            assert_eq!(parse_bytes(input).unwrap_err().code, 2, "{input}");
        }
    }
}
