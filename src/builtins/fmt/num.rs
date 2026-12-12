use crate::builtins::fmt::util::{self, FmtError};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.num",
    description: "Format decimal numbers.",
    usage: "fmt.num [-d DECIMALS] [-g SIZE] [--thousands SEP] [--decimal SEP]\n        [--no-group] [--sign] [NUMBER...]\n\nFormat each decimal number with optional fixed precision and thousands\ngrouping. Grouping defaults to groups of three separated by commas.\nRounding is half away from zero. Inputs are plain decimals; exponent\nnotation is not accepted. With no NUMBER, read standard input line by\nline.\n\nOptions:\n  -d, --decimals N    Fixed number of fraction digits\n  -g, --group SIZE    Digits per group (default 3)\n      --thousands SEP Thousands separator (default ,)\n      --decimal SEP   Decimal separator (default .)\n      --no-group      Disable thousands grouping\n      --sign          Always print a sign",
    run: runner,
};

#[derive(Debug)]
struct Decimal {
    negative: bool,
    integer: Vec<u8>,
    fraction: Vec<u8>,
}

#[derive(Debug)]
struct Options {
    decimals: Option<usize>,
    group: Option<usize>,
    thousands: String,
    decimal: String,
    sign: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            decimals: None,
            group: Some(3),
            thousands: ",".to_string(),
            decimal: ".".to_string(),
            sign: false,
        }
    }
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, num(args))
}

fn num(args: &[String]) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    util::map_inputs(&operands, |input| format_input(input, &options))?;
    Ok(0)
}

fn format_input(input: &str, options: &Options) -> Result<String, FmtError> {
    let decimal = parse_decimal(input)?;
    Ok(format_decimal(&decimal, options))
}

fn format_decimal(decimal: &Decimal, options: &Options) -> String {
    let (integer, fraction) = match options.decimals {
        Some(decimals) => round_to(decimal, decimals),
        None => (decimal.integer.clone(), decimal.fraction.clone()),
    };

    let is_zero =
        integer.iter().all(|digit| *digit == 0) && fraction.iter().all(|digit| *digit == 0);
    let mut result = String::new();
    if decimal.negative && !is_zero {
        result.push('-');
    } else if options.sign {
        result.push('+');
    }

    let integer_text = digits_to_string(&integer);
    match options.group {
        Some(size) => result.push_str(&group_digits(&integer_text, size, &options.thousands)),
        None => result.push_str(&integer_text),
    }
    if !fraction.is_empty() {
        result.push_str(&options.decimal);
        result.push_str(&digits_to_string(&fraction));
    }
    result
}

fn parse_decimal(input: &str) -> Result<Decimal, FmtError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(FmtError::usage(format!("invalid number: '{}'", input)));
    }

    let (negative, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text.strip_prefix('+').unwrap_or(text)),
    };
    if unsigned.is_empty() {
        return Err(FmtError::usage(format!("invalid number: '{}'", input)));
    }

    let mut parts = unsigned.split('.');
    let integer_part = parts.next().unwrap_or("");
    let fraction_part = parts.next().unwrap_or("");
    if parts.next().is_some()
        || (integer_part.is_empty() && fraction_part.is_empty())
        || !integer_part.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction_part.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(FmtError::usage(format!("invalid number: '{}'", input)));
    }
    if integer_part.len() + fraction_part.len() > util::MAX_NUM_DIGITS {
        return Err(FmtError::usage(format!(
            "number has more than {} digits: '{}'",
            util::MAX_NUM_DIGITS,
            input
        )));
    }

    let first_nonzero = integer_part
        .bytes()
        .position(|byte| byte != b'0')
        .unwrap_or(integer_part.len());
    let mut integer: Vec<u8> = integer_part[first_nonzero..]
        .bytes()
        .map(|byte| byte - b'0')
        .collect();
    if integer.is_empty() {
        integer.push(0);
    }

    let mut fraction: Vec<u8> = fraction_part.bytes().map(|byte| byte - b'0').collect();
    while fraction.last() == Some(&0) {
        fraction.pop();
    }

    let negative = negative && !(integer == [0] && fraction.is_empty());
    Ok(Decimal {
        negative,
        integer,
        fraction,
    })
}

fn round_to(decimal: &Decimal, decimals: usize) -> (Vec<u8>, Vec<u8>) {
    let mut integer = decimal.integer.clone();
    let mut fraction = decimal.fraction.clone();
    if fraction.len() <= decimals {
        fraction.resize(decimals, 0);
        return (integer, fraction);
    }

    let round_up = fraction[decimals] >= 5;
    fraction.truncate(decimals);
    if round_up {
        let mut index = fraction.len();
        loop {
            if index == 0 {
                increment_digits(&mut integer);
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
    (integer, fraction)
}

fn increment_digits(digits: &mut Vec<u8>) {
    let mut index = digits.len();
    loop {
        if index == 0 {
            digits.insert(0, 1);
            return;
        }
        index -= 1;
        if digits[index] == 9 {
            digits[index] = 0;
        } else {
            digits[index] += 1;
            return;
        }
    }
}

fn digits_to_string(digits: &[u8]) -> String {
    digits
        .iter()
        .map(|digit| char::from(b'0' + digit))
        .collect()
}

fn group_digits(digits: &str, size: usize, separator: &str) -> String {
    if size == 0 || separator.is_empty() || digits.len() <= size {
        return digits.to_string();
    }

    let mut result = String::with_capacity(digits.len() + digits.len() / size * separator.len());
    let length = digits.len();
    for (index, character) in digits.chars().enumerate() {
        if index > 0 && (length - index).is_multiple_of(size) {
            result.push_str(separator);
        }
        result.push(character);
    }
    result
}

fn parse_options(args: &[String]) -> Result<(Options, Vec<String>), FmtError> {
    let mut options = Options::default();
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
                util::MAX_NUM_DECIMALS,
            )?);
        } else if parse_options && matches!(argument, "-g" | "--group") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--group requires a value"));
            };
            let size: usize = value
                .parse()
                .map_err(|_| FmtError::usage(format!("invalid --group: {}", value)))?;
            if size == 0 {
                return Err(FmtError::usage("--group must be greater than zero"));
            }
            options.group = Some(size);
        } else if parse_options && argument == "--thousands" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--thousands requires a value"));
            };
            options.thousands = value.clone();
        } else if parse_options && argument == "--decimal" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--decimal requires a value"));
            };
            if value.is_empty() {
                return Err(FmtError::usage("--decimal must not be empty"));
            }
            options.decimal = value.clone();
        } else if parse_options && argument == "--no-group" {
            options.group = None;
        } else if parse_options && argument == "--sign" {
            options.sign = true;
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

    if options.group.is_some() && options.thousands == options.decimal {
        return Err(FmtError::usage(
            "--thousands and --decimal must be different",
        ));
    }
    Ok((options, positionals))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn fmt(input: &str, options: &Options) -> String {
        format_input(input, options).unwrap()
    }

    #[test]
    fn groups_and_preserves_input_fraction_digits() {
        let options = Options::default();
        assert_eq!(fmt("1234567.891", &options), "1,234,567.891");
        assert_eq!(fmt("0012.3400", &options), "12.34");
        assert_eq!(fmt("1.0", &options), "1");
    }

    #[test]
    fn fixed_precision_rounds_half_away_from_zero() {
        let options = Options {
            decimals: Some(2),
            ..Options::default()
        };
        assert_eq!(fmt("1234567.891", &options), "1,234,567.89");
        assert_eq!(fmt("1.005", &options), "1.01");
        assert_eq!(fmt("1.004", &options), "1.00");
        assert_eq!(fmt("-1.005", &options), "-1.01");
        assert_eq!(fmt("9.995", &options), "10.00");
        assert_eq!(fmt("-0.004", &options), "0.00");
    }

    #[test]
    fn custom_separators_and_group_sizes_work() {
        let mut options = Options {
            thousands: ".".to_string(),
            decimal: ",".to_string(),
            ..Options::default()
        };
        assert_eq!(fmt("1234.5", &options), "1.234,5");

        options.group = Some(4);
        assert_eq!(fmt("123456789", &options), "1.2345.6789");

        options.group = None;
        assert_eq!(fmt("123456789", &options), "123456789");
    }

    #[test]
    fn sign_and_zero_are_handled() {
        let options = Options {
            sign: true,
            ..Options::default()
        };
        assert_eq!(fmt("42", &options), "+42");
        assert_eq!(fmt("-0.0", &options), "+0");
    }

    #[test]
    fn decimals_are_padded_and_rounding_carries() {
        let options = Options {
            decimals: Some(3),
            ..Options::default()
        };
        assert_eq!(fmt("1.2", &options), "1.200");
        assert_eq!(fmt("1.9999", &options), "2.000");
    }

    #[test]
    fn signed_decimals_are_operands() {
        let (options, operands) = parse_options(&args(&["-1.5", "--", "-2"])).unwrap();
        assert_eq!(options.decimals, None);
        assert_eq!(operands, vec!["-1.5".to_string(), "-2".to_string()]);
    }

    #[test]
    fn invalid_numbers_are_usage_errors() {
        for input in ["", ".", "+", "1.2.3", "1e6", "abc"] {
            assert_eq!(
                format_input(input, &Options::default()).unwrap_err().code,
                2,
                "{input}"
            );
        }
    }

    #[test]
    fn option_conflicts_are_rejected() {
        let error = parse_options(&args(&["--thousands", ".", "--decimal", "."])).unwrap_err();
        assert_eq!(error.code, 2);
    }
}
