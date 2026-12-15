use super::usage_error;
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};
use chrono::{DateTime, Local, SecondsFormat, TimeZone, Utc};
use std::fmt::{Display, Write as _};
use std::io::Write as _;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "time.now",
    description: "Display the current date and time.",
    usage: "time.now [-u|--utc] [--iso | --timestamp | -f|--format FORMAT]\n\nDisplay the current date and time. The default is local time in ISO\n8601 / RFC 3339 format with its numeric UTC offset and second\nprecision. --timestamp prints integer Unix epoch seconds, and\n--format prints a custom strftime format.\n\nOptions:\n  -u, --utc          Use UTC instead of local time\n      --iso          Use ISO 8601 / RFC 3339 (default)\n      --timestamp    Use Unix epoch seconds\n  -f, --format FMT   Use a custom strftime format",
    run: runner,
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum OutputFormat {
    Iso,
    Timestamp,
    Custom(String),
}

#[derive(Debug)]
struct Options {
    utc: bool,
    format: OutputFormat,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            utc: false,
            format: OutputFormat::Iso,
        }
    }
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    let options = match parse_options(args) {
        Ok(options) => options,
        Err(message) => return usage_error(COMMAND_INFO.name, message),
    };
    let now = Local::now();
    match render_now(&now, &options) {
        Ok(line) => {
            let mut stdout = std::io::stdout().lock();
            if let Err(error) = writeln!(stdout, "{}", line) {
                let mut stderr = std::io::stderr().lock();
                let _ = writeln!(stderr, "cerf: time.now: write error: {}", error);
                return (ExecutionResult::KeepRunning, 1);
            }
            (ExecutionResult::KeepRunning, 0)
        }
        Err(message) => usage_error(COMMAND_INFO.name, message),
    }
}

fn parse_options(args: &[String]) -> Result<Options, String> {
    let mut options = Options::default();
    let mut selected = None;
    let mut index = 0;

    while index < args.len() {
        let argument = args[index].as_str();
        if matches!(argument, "-u" | "--utc") {
            options.utc = true;
        } else if argument == "--iso" {
            select_format(&mut selected, OutputFormat::Iso)?;
        } else if argument == "--timestamp" {
            select_format(&mut selected, OutputFormat::Timestamp)?;
        } else if matches!(argument, "-f" | "--format") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err("missing FORMAT for --format".to_string());
            };
            select_format(&mut selected, OutputFormat::Custom(value.clone()))?;
        } else if let Some(value) = argument.strip_prefix("--format=") {
            select_format(&mut selected, OutputFormat::Custom(value.to_string()))?;
        } else if argument.starts_with('-') && argument != "-" {
            return Err(format!("unknown option: {}", argument));
        } else {
            return Err(format!("unexpected operand: {}", argument));
        }
        index += 1;
    }

    if let Some(format) = selected {
        options.format = format;
    }
    Ok(options)
}

fn select_format(selected: &mut Option<OutputFormat>, format: OutputFormat) -> Result<(), String> {
    match selected {
        Some(existing) if *existing != format => {
            Err("only one of --iso, --timestamp, and --format may be used".to_string())
        }
        Some(_) => Ok(()),
        None => {
            *selected = Some(format);
            Ok(())
        }
    }
}

fn render_now(now: &DateTime<Local>, options: &Options) -> Result<String, String> {
    let utc_now = now.with_timezone(&Utc);
    match &options.format {
        OutputFormat::Iso if options.utc => Ok(format_iso(&utc_now, true)),
        OutputFormat::Iso => Ok(format_iso(now, false)),
        OutputFormat::Timestamp => Ok(now.timestamp().to_string()),
        OutputFormat::Custom(format) if options.utc => format_custom(&utc_now, format),
        OutputFormat::Custom(format) => format_custom(now, format),
    }
}

fn format_iso<Tz>(datetime: &DateTime<Tz>, use_z: bool) -> String
where
    Tz: TimeZone,
    Tz::Offset: Display,
{
    datetime.to_rfc3339_opts(SecondsFormat::Secs, use_z)
}

fn format_custom<Tz>(datetime: &DateTime<Tz>, format: &str) -> Result<String, String>
where
    Tz: TimeZone,
    Tz::Offset: Display,
{
    let mut output = String::new();
    write!(&mut output, "{}", datetime.format(format))
        .map_err(|_| format!("invalid format: '{}'", format))?;
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::FixedOffset;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn local_time() -> DateTime<FixedOffset> {
        FixedOffset::east_opt(7 * 3600)
            .unwrap()
            .with_ymd_and_hms(2026, 12, 15, 17, 55, 30)
            .unwrap()
    }

    fn utc_time() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 12, 15, 10, 55, 30).unwrap()
    }

    #[test]
    fn iso_output_includes_seconds_and_offset() {
        assert_eq!(
            format_iso(&local_time(), false),
            "2026-12-15T17:55:30+07:00"
        );
        assert_eq!(format_iso(&utc_time(), true), "2026-12-15T10:55:30Z");
    }

    #[test]
    fn custom_format_renders_and_rejects_invalid_specifiers() {
        assert_eq!(
            format_custom(&local_time(), "%Y-%m-%d %H:%M:%S").unwrap(),
            "2026-12-15 17:55:30"
        );
        assert!(format_custom(&utc_time(), "%Q").is_err());
    }

    #[test]
    fn options_select_formats_and_utc() {
        let options = parse_options(&args(&["--utc", "--format", "%H:%M"])).unwrap();
        assert!(options.utc);
        assert_eq!(options.format, OutputFormat::Custom("%H:%M".to_string()));

        let options = parse_options(&args(&["--format=%Y"])).unwrap();
        assert_eq!(options.format, OutputFormat::Custom("%Y".to_string()));

        assert!(parse_options(&args(&["--iso", "--iso"])).is_ok());
        assert!(parse_options(&args(&["--iso", "--timestamp"])).is_err());
        assert!(parse_options(&args(&["--format"])).is_err());
        assert!(parse_options(&args(&["--bogus"])).is_err());
        assert!(parse_options(&args(&["extra"])).is_err());
    }
}
