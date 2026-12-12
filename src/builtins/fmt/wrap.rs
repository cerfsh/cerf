use crate::builtins::fmt::util::{self, FmtError};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.wrap",
    description: "Wrap text to a display width.",
    usage: "fmt.wrap [-w WIDTH] [--no-break-words] [STRING...]\n\nWrap each input line to WIDTH terminal columns. Existing newlines are\nhard breaks; each input line is wrapped as a separate paragraph.\nLeading whitespace is preserved when it fits, and internal whitespace\nis collapsed. Long words are hard-broken unless --no-break-words is\ngiven. WIDTH defaults to COLUMNS, or 80 when COLUMNS is unavailable.\nWith no STRING, read standard input line by line.\n\nOptions:\n  -w, --width WIDTH   Maximum display width\n      --no-break-words Keep overlong words intact",
    run: runner,
};

#[derive(Default)]
struct Options {
    width: Option<usize>,
    break_words: bool,
}

/// Upper bound for expanded wrapped output from one input record. Repeating a
/// long indent on many wrapped lines can otherwise amplify a small input
/// hundreds of times over.
const MAX_WRAP_OUTPUT_BYTES: usize = 64 * 1024 * 1024;

pub fn runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, wrap(args, state))
}

fn wrap(args: &[String], state: &ShellState) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    let width = match options.width {
        Some(width) => width,
        None => default_width(state),
    };
    if width == 0 {
        return Err(FmtError::usage("--width must be greater than zero"));
    }
    let break_words = options.break_words;
    util::map_inputs(&operands, |input| wrap_input(input, width, break_words))?;
    Ok(0)
}

fn default_width(state: &ShellState) -> usize {
    state
        .get_var_string("COLUMNS")
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|width| (1..=util::MAX_WIDTH).contains(width))
        .unwrap_or(80)
}

fn wrap_input(input: &str, width: usize, break_words: bool) -> Result<String, FmtError> {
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
        if !first {
            check_wrap_output_size(result.len(), 1)?;
            result.push('\n');
        }
        first = false;
        let line = if terminated {
            line.strip_suffix('\r').unwrap_or(line)
        } else {
            line
        };
        append_wrapped_line(&mut result, line, width, break_words)?;
    }
    Ok(result)
}

fn append_wrapped_line(
    output: &mut String,
    input: &str,
    width: usize,
    break_words: bool,
) -> Result<(), FmtError> {
    let content = input.trim_start_matches(char::is_whitespace);
    let leading = &input[..input.len() - content.len()];
    let content = content.trim_end();
    if content.is_empty() {
        return Ok(());
    }

    let indent_width = util::indent_column_width(leading);
    let (prefix, available) = if indent_width < width {
        (leading, width - indent_width)
    } else {
        ("", width)
    };

    let mut first = true;
    let mut current = String::new();
    let mut current_width = 0;

    for word in content.split_whitespace() {
        let word_width = util::display_width(word);
        let needed = if current.is_empty() {
            word_width
        } else {
            current_width + 1 + word_width
        };
        if needed <= available {
            if !current.is_empty() {
                current.push(' ');
                current_width += 1;
            }
            current.push_str(word);
            current_width += word_width;
            continue;
        }

        if !current.is_empty() {
            push_wrapped_line(output, &mut first, prefix, &current)?;
            current.clear();
            current_width = 0;
        }

        if word_width <= available {
            current.push_str(word);
            current_width = word_width;
        } else if break_words {
            let chunks = util::split_width(word, available);
            if let Some((last, rest)) = chunks.split_last() {
                for chunk in rest {
                    push_wrapped_line(output, &mut first, prefix, chunk)?;
                }
                current.push_str(last);
                current_width = util::display_width(last);
            }
        } else {
            push_wrapped_line(output, &mut first, prefix, word)?;
        }
    }

    if !current.is_empty() {
        push_wrapped_line(output, &mut first, prefix, &current)?;
    }
    Ok(())
}

fn push_wrapped_line(
    output: &mut String,
    first: &mut bool,
    prefix: &str,
    line: &str,
) -> Result<(), FmtError> {
    let separator = usize::from(!*first);
    let additional = separator
        .checked_add(prefix.len())
        .and_then(|bytes| bytes.checked_add(line.len()))
        .ok_or_else(|| FmtError::runtime("wrapped output is too large"))?;
    check_wrap_output_size(output.len(), additional)?;
    if !*first {
        output.push('\n');
    }
    *first = false;
    output.push_str(prefix);
    output.push_str(line);
    Ok(())
}

fn check_wrap_output_size(current: usize, additional: usize) -> Result<(), FmtError> {
    let total = current
        .checked_add(additional)
        .ok_or_else(|| FmtError::runtime("wrapped output is too large"))?;
    if total > MAX_WRAP_OUTPUT_BYTES {
        return Err(FmtError::runtime(format!(
            "wrapped output exceeds {} bytes; reduce the width or input size",
            MAX_WRAP_OUTPUT_BYTES
        )));
    }
    Ok(())
}

fn parse_options(args: &[String]) -> Result<(Options, Vec<String>), FmtError> {
    let mut options = Options {
        width: None,
        break_words: true,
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
        } else if parse_options && argument == "--no-break-words" {
            options.break_words = false;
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

    fn wrapped(input: &str, width: usize, break_words: bool) -> String {
        wrap_input(input, width, break_words).unwrap()
    }

    #[test]
    fn wraps_at_word_boundaries() {
        assert_eq!(
            wrapped("the quick brown fox", 10, true),
            "the quick\nbrown fox"
        );
        assert_eq!(wrapped("one two three", 7, true), "one two\nthree");
    }

    #[test]
    fn long_words_are_broken_by_default() {
        assert_eq!(wrapped("abcdefgh", 5, true), "abcde\nfgh");
        assert_eq!(wrapped("ab 日本語", 5, true), "ab\n日本\n語");
    }

    #[test]
    fn long_words_can_overflow() {
        assert_eq!(wrapped("abcdefgh", 5, false), "abcdefgh");
        assert_eq!(wrapped("ab abcdefgh", 5, false), "ab\nabcdefgh");
    }

    #[test]
    fn leading_indent_is_preserved_when_it_fits() {
        assert_eq!(
            wrapped("  the quick brown fox", 12, true),
            "  the quick\n  brown fox"
        );
        assert_eq!(wrapped("    abcdef", 3, true), "abc\ndef");
    }

    #[test]
    fn blank_lines_stay_blank() {
        assert_eq!(wrapped("", 10, true), "");
        assert_eq!(wrapped("   ", 10, true), "");
    }

    #[test]
    fn multiline_operands_are_wrapped_as_separate_lines() {
        assert_eq!(
            wrapped("the quick\nbrown fox", 10, true),
            "the quick\nbrown fox"
        );
        assert_eq!(wrapped("a\n\nb", 10, true), "a\n\nb");
        assert_eq!(wrapped("a\n", 10, true), "a");
        assert_eq!(wrapped("  a\n  b", 10, true), "  a\n  b");
        assert_eq!(wrapped("a\r\nb\r\n", 10, true), "a\nb");
    }

    #[test]
    fn expanded_output_is_bounded() {
        let mut input = " ".repeat(util::MAX_WIDTH - 1);
        input.push_str(&"a ".repeat(100));
        let error = wrap_input(&input, util::MAX_WIDTH, true).unwrap_err();
        assert_eq!(error.code, 2);
    }

    #[test]
    fn options_are_parsed() {
        let arguments = args(&["-w", "20", "--no-break-words", "text"]);
        let (options, operands) = parse_options(&arguments).unwrap();
        assert_eq!(options.width, Some(20));
        assert!(!options.break_words);
        assert_eq!(operands, vec!["text".to_string()]);
    }

    #[test]
    fn zero_width_is_a_usage_error() {
        let state = ShellState::new();
        assert_eq!(
            wrap(&args(&["-w", "0", "text"]), &state).unwrap_err().code,
            2
        );
    }
}
