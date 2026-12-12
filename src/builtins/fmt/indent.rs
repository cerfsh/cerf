use crate::builtins::fmt::util::{self, FmtError};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.indent",
    description: "Indent or unindent lines of text.",
    usage: "fmt.indent [-n SIZE] [--tab] [--unindent] [--blank] [STRING...]\n\nAdd SIZE indent units to each input line, or remove up to SIZE units\nwith --unindent. The default unit is one space and SIZE defaults to 4;\n--tab uses tab characters. Blank lines are left empty unless --blank is\ngiven. With no STRING, read standard input line by line.\n\nOptions:\n  -n, --size SIZE   Number of indent units (default 4)\n      --tab         Indent with tabs instead of spaces\n      --unindent    Remove leading indent instead of adding it\n      --blank       Also indent blank lines",
    run: runner,
};

#[derive(Default)]
struct Options {
    size: Option<usize>,
    tab: bool,
    unindent: bool,
    blank: bool,
}

/// Upper bound for expanded indented output from one input record. Repeating a
/// long indent on every line can otherwise amplify a small input hundreds of
/// times over.
const MAX_INDENT_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, indent(args))
}

fn indent(args: &[String]) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    let size = options.size.unwrap_or(4);
    util::map_inputs(&operands, |input| {
        indent_input(input, size, options.tab, options.unindent, options.blank)
    })?;
    Ok(0)
}

fn indent_input(
    input: &str,
    size: usize,
    tab: bool,
    unindent: bool,
    blank: bool,
) -> Result<String, FmtError> {
    let mut result = String::with_capacity(input.len());
    let mut first = true;
    let mut lines = input.split('\n').peekable();
    while let Some(line) = lines.next() {
        let terminated = lines.peek().is_some();
        // A terminating newline ends the last line; it does not start a new
        // one. An empty input is still one empty line.
        if !terminated && line.is_empty() && !input.is_empty() {
            break;
        }
        let line = if terminated {
            line.strip_suffix('\r').unwrap_or(line)
        } else {
            line
        };
        let separator = usize::from(!first);
        let additional = separator
            .checked_add(projected_line_bytes(line, size, tab, unindent, blank))
            .ok_or_else(indent_output_too_large)?;
        check_indent_output_size(result.len(), additional)?;
        if !first {
            result.push('\n');
        }
        first = false;
        result.push_str(&indent_line(line, size, tab, unindent, blank));
    }
    Ok(result)
}

/// Byte length of the line that `indent_line` will produce, without allocating
/// it first.
fn projected_line_bytes(input: &str, size: usize, tab: bool, unindent: bool, blank: bool) -> usize {
    if unindent {
        unindent_prefix(input, size, tab).len()
    } else if !blank && input.trim().is_empty() {
        input.len()
    } else {
        input.len().saturating_add(size)
    }
}

fn check_indent_output_size(current: usize, additional: usize) -> Result<(), FmtError> {
    let total = current
        .checked_add(additional)
        .ok_or_else(indent_output_too_large)?;
    if total > MAX_INDENT_OUTPUT_BYTES {
        return Err(FmtError::runtime(format!(
            "indented output exceeds {} bytes; reduce the indent or input size",
            MAX_INDENT_OUTPUT_BYTES
        )));
    }
    Ok(())
}

fn indent_output_too_large() -> FmtError {
    FmtError::runtime("indented output is too large")
}

fn indent_line(input: &str, size: usize, tab: bool, unindent: bool, blank: bool) -> String {
    if unindent {
        return unindent_input(input, size, tab);
    }
    if !blank && input.trim().is_empty() {
        return input.to_string();
    }

    let unit = if tab { "\t" } else { " " };
    let mut result = String::with_capacity(input.len() + size * unit.len());
    for _ in 0..size {
        result.push_str(unit);
    }
    result.push_str(input);
    result
}

fn unindent_input(input: &str, size: usize, tab: bool) -> String {
    unindent_prefix(input, size, tab).to_string()
}

fn unindent_prefix(input: &str, size: usize, tab: bool) -> &str {
    let unit = if tab { '\t' } else { ' ' };
    let mut result = input;
    for _ in 0..size {
        let Some(rest) = result.strip_prefix(unit) else {
            break;
        };
        result = rest;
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
        } else if parse_options && matches!(argument, "-n" | "--size") {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--size requires a value"));
            };
            options.size = Some(util::parse_bounded(value, "--size", util::MAX_INDENT)?);
        } else if parse_options && argument == "--tab" {
            options.tab = true;
        } else if parse_options && argument == "--unindent" {
            options.unindent = true;
        } else if parse_options && argument == "--blank" {
            options.blank = true;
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

    fn indented(input: &str, size: usize, tab: bool, unindent: bool, blank: bool) -> String {
        indent_input(input, size, tab, unindent, blank).unwrap()
    }

    #[test]
    fn indents_each_non_blank_line() {
        assert_eq!(indented("a", 2, false, false, false), "  a");
        assert_eq!(indented("", 2, false, false, false), "");
        assert_eq!(indented("", 2, false, false, true), "  ");
    }

    #[test]
    fn multiline_operands_are_processed_line_by_line() {
        assert_eq!(indented("a\nb", 2, false, false, false), "  a\n  b");
        assert_eq!(indented("a\n\nb\n", 1, false, false, false), " a\n\n b");
        assert_eq!(indented("  a\n    b\n", 1, false, true, false), " a\n   b");
        assert_eq!(indented("a\r\nb\r\n", 1, false, false, false), " a\n b");
    }

    #[test]
    fn multiline_blank_lines_follow_the_blank_option() {
        assert_eq!(indented("a\n\nb", 1, false, false, true), " a\n \n b");
    }

    #[test]
    fn tabs_are_used_when_requested() {
        assert_eq!(indented("a", 2, true, false, false), "\t\ta");
    }

    #[test]
    fn unindent_removes_up_to_the_requested_units() {
        assert_eq!(unindent_input("    a", 2, false), "  a");
        assert_eq!(unindent_input("  a", 4, false), "a");
        assert_eq!(unindent_input(" \ta", 4, false), "\ta");
        assert_eq!(unindent_input("\t\ta", 1, true), "\ta");
        assert_eq!(unindent_input("a", 4, false), "a");
    }

    #[test]
    fn zero_size_is_a_no_op() {
        assert_eq!(indented("a", 0, false, false, false), "a");
        assert_eq!(indented(" a", 0, false, true, false), " a");
    }

    #[test]
    fn expanded_output_is_bounded() {
        let mut input = " ".repeat(util::MAX_INDENT - 1);
        input.push_str(&"a\n".repeat(100));
        let error = indent_input(&input, util::MAX_INDENT, false, false, true).unwrap_err();
        assert_eq!(error.code, 2);
    }

    #[test]
    fn options_are_parsed() {
        let arguments = args(&["-n", "2", "--tab", "--unindent", "--blank", "x"]);
        let (options, operands) = parse_options(&arguments).unwrap();
        assert_eq!(options.size, Some(2));
        assert!(options.tab);
        assert!(options.unindent);
        assert!(options.blank);
        assert_eq!(operands, vec!["x".to_string()]);
    }

    #[test]
    fn invalid_size_is_a_usage_error() {
        assert_eq!(indent(&args(&["-n", "-1", "x"])).unwrap_err().code, 2);
        assert_eq!(
            indent(&args(&["-n", "2", "--bogus", "x"]))
                .unwrap_err()
                .code,
            2
        );
    }
}
