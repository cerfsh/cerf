use std::time::Duration;

const NANOS_PER_MILLISECOND: u128 = 1_000_000;
const NANOS_PER_SECOND: u128 = 1_000_000_000;
const NANOS_PER_MINUTE: u128 = 60 * NANOS_PER_SECOND;

// Windows treats a timeout of u32::MAX milliseconds as INFINITE, and sleep
// implementations may round fractional durations up to the next millisecond,
// so keep every accepted sleep strictly below that sentinel.
const MAX_SLEEP: Duration = Duration::from_millis(u32::MAX as u64 - 1);

/// Parse a list of durations and return their sum.
///
/// Each argument is a decimal number followed by `ms`, `s`, or `m`. A bare
/// number is seconds. All arguments are validated before the caller sleeps.
pub fn parse_args(args: &[String]) -> Result<Duration, String> {
    if args.is_empty() {
        return Err("missing DURATION".to_string());
    }

    let mut total = Duration::ZERO;
    for argument in args {
        let duration = parse_duration(argument)?;
        total = total
            .checked_add(duration)
            .ok_or_else(|| "total duration is out of range".to_string())?;
    }

    if total > MAX_SLEEP {
        return Err("duration exceeds the maximum sleep of 49 days".to_string());
    }
    Ok(total)
}

fn parse_duration(argument: &str) -> Result<Duration, String> {
    if let Some(rest) = argument.strip_prefix('-')
        && rest.starts_with(|character: char| character.is_ascii_digit() || character == '.')
    {
        return Err(format!("duration must not be negative: '{}'", argument));
    }

    let text = argument.strip_prefix('+').unwrap_or(argument);
    let split = text
        .find(|character: char| !character.is_ascii_digit() && character != '.')
        .unwrap_or(text.len());
    let (number, unit) = text.split_at(split);
    let unit_nanos = match unit {
        "" | "s" => NANOS_PER_SECOND,
        "ms" => NANOS_PER_MILLISECOND,
        "m" => NANOS_PER_MINUTE,
        _ => {
            return Err(format!(
                "invalid duration unit in '{}' (expected ms, s, or m)",
                argument
            ));
        }
    };

    let mut parts = number.split('.');
    let integer = parts.next().unwrap_or("");
    let fraction = parts.next().unwrap_or("");
    if parts.next().is_some()
        || (integer.is_empty() && fraction.is_empty())
        || !integer.bytes().all(|byte| byte.is_ascii_digit())
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return Err(format!("invalid duration: '{}'", argument));
    }
    if fraction.len() > 9 {
        return Err(format!(
            "duration has more than 9 fractional digits: '{}'",
            argument
        ));
    }

    let integer_nanos = parse_u128(integer, argument)?
        .checked_mul(unit_nanos)
        .ok_or_else(|| format!("duration out of range: '{}'", argument))?;

    let fraction_nanos = if fraction.is_empty() {
        0
    } else {
        let numerator = parse_u128(fraction, argument)?
            .checked_mul(unit_nanos)
            .ok_or_else(|| format!("duration out of range: '{}'", argument))?;
        let denominator = 10u128.pow(fraction.len() as u32);
        if numerator % denominator != 0 {
            return Err(format!(
                "duration has sub-nanosecond precision: '{}'",
                argument
            ));
        }
        numerator / denominator
    };

    let total_nanos = integer_nanos
        .checked_add(fraction_nanos)
        .ok_or_else(|| format!("duration out of range: '{}'", argument))?;
    let seconds = u64::try_from(total_nanos / NANOS_PER_SECOND)
        .map_err(|_| format!("duration out of range: '{}'", argument))?;
    let nanos = (total_nanos % NANOS_PER_SECOND) as u32;
    Ok(Duration::new(seconds, nanos))
}

fn parse_u128(digits: &str, argument: &str) -> Result<u128, String> {
    if digits.is_empty() {
        return Ok(0);
    }
    digits
        .parse()
        .map_err(|_| format!("duration out of range: '{}'", argument))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn parses_supported_units_and_fractions() {
        assert_eq!(parse_duration("250ms").unwrap(), Duration::from_millis(250));
        assert_eq!(parse_duration("1.5s").unwrap(), Duration::from_millis(1500));
        assert_eq!(parse_duration("2m").unwrap(), Duration::from_secs(120));
        assert_eq!(parse_duration("1").unwrap(), Duration::from_secs(1));
        assert_eq!(parse_duration(".5s").unwrap(), Duration::from_millis(500));
        assert_eq!(parse_duration("1.s").unwrap(), Duration::from_secs(1));
        assert_eq!(parse_duration("+1s").unwrap(), Duration::from_secs(1));
        assert_eq!(parse_duration("0.25m").unwrap(), Duration::from_secs(15));
        assert_eq!(parse_duration("0s").unwrap(), Duration::ZERO);
    }

    #[test]
    fn sums_multiple_arguments() {
        assert_eq!(
            parse_args(&args(&["1m", "30s"])).unwrap(),
            Duration::from_secs(90)
        );
        assert_eq!(
            parse_args(&args(&["500ms", "250ms"])).unwrap(),
            Duration::from_millis(750)
        );
        assert_eq!(
            parse_args(&args(&["1s", "0.5s"])).unwrap(),
            Duration::from_millis(1500)
        );
    }

    #[test]
    fn rejects_malformed_and_negative_durations() {
        for input in [
            "", "-1s", "+", ".", "ms", "1x", "1.2.3s", "1e3s", " 1s", "1s ", "1 s", "1m30s",
        ] {
            assert!(parse_duration(input).is_err(), "{input:?}");
        }
        assert!(parse_args(&[]).is_err());
        assert_eq!(
            parse_duration("-1s").unwrap_err(),
            "duration must not be negative: '-1s'"
        );
    }

    #[test]
    fn rejects_unrepresentable_or_excessive_durations() {
        for input in [
            "0.0000000001s",
            "0.000000001ms",
            "340282366920938463463374607431768211456s",
            "18446744073709551616s",
        ] {
            assert!(parse_duration(input).is_err(), "{input:?}");
        }
        assert!(parse_args(&args(&["80000m"])).is_err());
    }

    #[test]
    fn rejects_durations_at_or_above_windows_maximum() {
        assert_eq!(
            parse_args(&args(&["4294967294ms"])).unwrap(),
            Duration::from_millis(u32::MAX as u64 - 1)
        );
        assert!(parse_args(&args(&["4294967295ms"])).is_err());
        assert!(parse_args(&args(&["4294967294.999ms"])).is_err());
    }
}
