use crate::builtins::fmt::util::{self, Align, FmtError};
use crate::builtins::registry::CommandInfo;
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fmt.table",
    description: "Align tabular data into columns.",
    usage: "fmt.table [--sep SEP | --ws] [--gap N] [--align SPEC] [--trim]\n          [--header] [--border [--ascii]] [ROW...]\n\nAlign tabular data into columns. Each input line is a row, split on SEP\n(a tab by default) or on runs of whitespace with --ws. Columns are\nmeasured in terminal display columns. Without --border, columns are\nseparated by --gap spaces (default 2) and trailing padding is omitted.\n--border draws a box; --ascii uses ASCII characters instead of light\nbox drawing. --align takes a comma-separated list of l, r, c, or auto\nfor each column, with the last value repeating. Auto right-aligns\ncolumns whose non-empty cells are numeric; --header excludes the\nfirst row from that check and draws a rule under it. --trim removes\nwhitespace around each cell. With no ROW, read standard input line\nby line.\n\nOptions:\n      --sep SEP       Field separator (default \\t; supports \\t, \\n, \\r, \\\\, \\xNN)\n      --ws            Split on runs of whitespace\n      --gap N         Spaces between plain columns (default 2)\n      --align SPEC    Per-column l, r, c, or auto; comma-separated\n      --trim          Trim whitespace around each cell\n      --header        Treat the first row as a header\n      --border        Draw a border around the table\n      --ascii         Use ASCII border characters",
    run: runner,
};

const DEFAULT_GAP: usize = 2;
const MAX_TABLE_ROWS: usize = 100_000;
const MAX_TABLE_COLUMNS: usize = 1_024;
const MAX_TABLE_BYTES: usize = 64 * 1024 * 1024;
const MAX_TABLE_OUTPUT_BYTES: usize = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
enum AlignSpec {
    Left,
    Right,
    Center,
    Auto,
}

impl AlignSpec {
    fn parse(value: &str) -> Result<Self, FmtError> {
        match value {
            "l" | "left" => Ok(Self::Left),
            "r" | "right" => Ok(Self::Right),
            "c" | "center" => Ok(Self::Center),
            "a" | "auto" => Ok(Self::Auto),
            _ => Err(FmtError::usage(format!("unknown alignment: {}", value))),
        }
    }
}

#[derive(Debug)]
struct Options {
    separator: String,
    whitespace: bool,
    gap: Option<usize>,
    align: Vec<AlignSpec>,
    trim: bool,
    header: bool,
    border: bool,
    ascii: bool,
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, table(args))
}

fn table(args: &[String]) -> util::Outcome {
    let (options, operands) = parse_options(args)?;
    let rows = collect_rows(&operands, &options)?;
    if rows.is_empty() {
        return Ok(0);
    }

    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    let widths = column_widths(&rows, columns);
    let aligns = resolve_alignments(&rows, columns, &options);
    check_output_size(&rows, &widths, &options)?;
    write_table(&rows, &widths, &aligns, &options)?;
    Ok(0)
}

fn parse_options(args: &[String]) -> Result<(Options, Vec<String>), FmtError> {
    let mut options = Options {
        separator: "\t".to_string(),
        whitespace: false,
        gap: None,
        align: Vec::new(),
        trim: false,
        header: false,
        border: false,
        ascii: false,
    };
    let mut explicit_separator = false;
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;

    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && argument == "--sep" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--sep requires a value"));
            };
            options.separator = decode_separator(value)?;
            explicit_separator = true;
        } else if parse_options && argument == "--ws" {
            options.whitespace = true;
        } else if parse_options && argument == "--gap" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--gap requires a value"));
            };
            options.gap = Some(util::parse_bounded(value, "--gap", util::MAX_WIDTH)?);
        } else if parse_options && argument == "--align" {
            index += 1;
            let Some(value) = args.get(index) else {
                return Err(FmtError::usage("--align requires a value"));
            };
            options.align = parse_alignment(value)?;
        } else if parse_options && argument == "--trim" {
            options.trim = true;
        } else if parse_options && argument == "--header" {
            options.header = true;
        } else if parse_options && argument == "--border" {
            options.border = true;
        } else if parse_options && argument == "--ascii" {
            options.ascii = true;
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(FmtError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    if options.whitespace && explicit_separator {
        return Err(FmtError::usage("--sep and --ws cannot be used together"));
    }
    if options.border && options.gap.is_some() {
        return Err(FmtError::usage("--gap cannot be used with --border"));
    }

    Ok((options, positionals))
}

fn parse_alignment(value: &str) -> Result<Vec<AlignSpec>, FmtError> {
    if value.trim().is_empty() {
        return Err(FmtError::usage("--align requires a value"));
    }
    value
        .split(',')
        .map(|part| {
            let token = part.trim();
            if token.is_empty() {
                Err(FmtError::usage("--align contains an empty value"))
            } else {
                AlignSpec::parse(token)
            }
        })
        .collect()
}

fn decode_separator(value: &str) -> Result<String, FmtError> {
    let mut decoded = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            decoded.push(ch);
            continue;
        }
        match chars.next() {
            Some('t') => decoded.push('\t'),
            Some('n') => decoded.push('\n'),
            Some('r') => decoded.push('\r'),
            Some('\\') => decoded.push('\\'),
            Some('x') => {
                let mut code = 0u32;
                for _ in 0..2 {
                    let Some(digit) = chars.next() else {
                        return Err(FmtError::usage("incomplete \\x escape in --sep"));
                    };
                    let Some(value) = digit.to_digit(16) else {
                        return Err(FmtError::usage(format!(
                            "invalid \\x escape in --sep: {}",
                            digit
                        )));
                    };
                    code = code * 16 + value;
                }
                decoded.push(char::from(code as u8));
            }
            Some(other) => {
                return Err(FmtError::usage(format!(
                    "unknown escape in --sep: \\{}",
                    other
                )));
            }
            None => return Err(FmtError::usage("trailing backslash in --sep")),
        }
    }
    if decoded.is_empty() {
        return Err(FmtError::usage("--sep requires a non-empty separator"));
    }
    Ok(decoded)
}

fn collect_rows(operands: &[String], options: &Options) -> Result<Vec<Vec<String>>, FmtError> {
    let mut rows = Vec::new();
    let mut bytes = 0usize;
    util::for_each_input(operands, |line| {
        if rows.len() >= MAX_TABLE_ROWS {
            return Err(FmtError::runtime(format!(
                "input exceeds {} rows",
                MAX_TABLE_ROWS
            )));
        }
        bytes = bytes
            .checked_add(line.len())
            .ok_or_else(|| FmtError::runtime("table input is too large"))?;
        if bytes > MAX_TABLE_BYTES {
            return Err(FmtError::runtime(format!(
                "input exceeds {} bytes",
                MAX_TABLE_BYTES
            )));
        }
        let fields = split_row(line, options);
        if fields.len() > MAX_TABLE_COLUMNS {
            return Err(FmtError::runtime(format!(
                "row has more than {} columns",
                MAX_TABLE_COLUMNS
            )));
        }
        rows.push(fields);
        Ok(true)
    })?;
    Ok(rows)
}

fn split_row(line: &str, options: &Options) -> Vec<String> {
    let mut fields = Vec::new();
    if options.whitespace {
        for field in line.split_whitespace() {
            fields.push(field.to_string());
            if fields.len() > MAX_TABLE_COLUMNS {
                break;
            }
        }
    } else {
        for field in line.split(&options.separator) {
            fields.push(field.to_string());
            if fields.len() > MAX_TABLE_COLUMNS {
                break;
            }
        }
    }
    if fields.is_empty() {
        fields.push(String::new());
    }
    if options.trim {
        for field in &mut fields {
            if field.trim().len() != field.len() {
                *field = field.trim().to_string();
            }
        }
    }
    fields
}

fn column_widths(rows: &[Vec<String>], columns: usize) -> Vec<usize> {
    let mut widths = vec![0; columns];
    for row in rows {
        for (index, cell) in row.iter().enumerate() {
            widths[index] = widths[index].max(util::display_width(cell));
        }
    }
    widths
}

fn resolve_alignments(rows: &[Vec<String>], columns: usize, options: &Options) -> Vec<Align> {
    let fallback = options.align.last().copied().unwrap_or(AlignSpec::Left);
    (0..columns)
        .map(|column| {
            let spec = options.align.get(column).copied().unwrap_or(fallback);
            match spec {
                AlignSpec::Left => Align::Left,
                AlignSpec::Right => Align::Right,
                AlignSpec::Center => Align::Center,
                AlignSpec::Auto => {
                    if numeric_column(rows, column, options.header) {
                        Align::Right
                    } else {
                        Align::Left
                    }
                }
            }
        })
        .collect()
}

fn numeric_column(rows: &[Vec<String>], column: usize, header: bool) -> bool {
    let mut saw_number = false;
    for row in rows.iter().skip(if header { 1 } else { 0 }) {
        let Some(cell) = row.get(column) else {
            continue;
        };
        let cell = cell.trim();
        if cell.is_empty() {
            continue;
        }
        if !util::is_decimal_like(cell) {
            return false;
        }
        saw_number = true;
    }
    saw_number
}

fn estimate_output_bytes(
    rows: &[Vec<String>],
    widths: &[usize],
    options: &Options,
) -> Option<usize> {
    let columns = widths.len();
    let mut lines = rows.len();
    if options.border {
        lines = lines.checked_add(2)?;
    }
    let header_rule = options.header && rows.len() > 1;
    if header_rule {
        lines = lines.checked_add(1)?;
    }

    let style = if options.ascii {
        BorderStyle::Ascii
    } else {
        BorderStyle::Unicode
    };
    let horizontal = border_horizontal(style).len_utf8();
    let vertical = border_vertical(style).len_utf8();

    // Every rendered line is followed by a newline.
    let mut total = lines;

    if options.border {
        let (left, middle, right) = border_edges(style, RulePart::Top);
        let mut rule_bytes = left
            .len_utf8()
            .checked_add(right.len_utf8())?
            .checked_add(middle.len_utf8().checked_mul(columns.saturating_sub(1))?)?;
        for width in widths {
            rule_bytes = rule_bytes.checked_add(width.checked_add(2)?.checked_mul(horizontal)?)?;
        }
        let rule_count = 2 + usize::from(header_rule);
        total = total.checked_add(rule_bytes.checked_mul(rule_count)?)?;

        for row in rows {
            let mut line_bytes = vertical.checked_mul(columns.checked_add(1)?)?;
            line_bytes = line_bytes.checked_add(columns.checked_mul(2)?)?;
            for (index, width) in widths.iter().enumerate() {
                let cell = row.get(index).map(String::as_str).unwrap_or("");
                line_bytes = line_bytes
                    .checked_add(cell.len())?
                    .checked_add(width.saturating_sub(util::display_width(cell)))?;
            }
            total = total.checked_add(line_bytes)?;
        }
    } else {
        let gap = options.gap.unwrap_or(DEFAULT_GAP);
        for row in rows {
            let display_len = row
                .iter()
                .rposition(|cell| !cell.is_empty())
                .map_or(1, |index| index + 1)
                .min(columns);
            let mut line_bytes = gap.checked_mul(display_len.saturating_sub(1))?;
            for (index, width) in widths.iter().enumerate().take(display_len) {
                let cell = row.get(index).map(String::as_str).unwrap_or("");
                line_bytes = line_bytes
                    .checked_add(cell.len())?
                    .checked_add(width.saturating_sub(util::display_width(cell)))?;
            }
            total = total.checked_add(line_bytes)?;
        }

        if header_rule {
            let mut rule_bytes = gap.checked_mul(columns.saturating_sub(1))?;
            for width in widths {
                rule_bytes = rule_bytes.checked_add(horizontal.checked_mul(*width)?)?;
            }
            total = total.checked_add(rule_bytes)?;
        }
    }

    Some(total)
}

fn check_output_size(
    rows: &[Vec<String>],
    widths: &[usize],
    options: &Options,
) -> Result<(), FmtError> {
    match estimate_output_bytes(rows, widths, options) {
        Some(bytes) if bytes <= MAX_TABLE_OUTPUT_BYTES => Ok(()),
        Some(_) => Err(FmtError::runtime(format!(
            "estimated output exceeds {} bytes; narrow the table or split it",
            MAX_TABLE_OUTPUT_BYTES
        ))),
        None => Err(FmtError::runtime("table output is too large")),
    }
}

#[derive(Clone, Copy)]
enum BorderStyle {
    Unicode,
    Ascii,
}

#[derive(Clone, Copy)]
enum RulePart {
    Top,
    Middle,
    Bottom,
}

fn border_horizontal(style: BorderStyle) -> char {
    match style {
        BorderStyle::Unicode => '─',
        BorderStyle::Ascii => '-',
    }
}

fn border_vertical(style: BorderStyle) -> char {
    match style {
        BorderStyle::Unicode => '│',
        BorderStyle::Ascii => '|',
    }
}

fn border_edges(style: BorderStyle, part: RulePart) -> (char, char, char) {
    match style {
        BorderStyle::Unicode => match part {
            RulePart::Top => ('┌', '┬', '┐'),
            RulePart::Middle => ('├', '┼', '┤'),
            RulePart::Bottom => ('└', '┴', '┘'),
        },
        BorderStyle::Ascii => ('+', '+', '+'),
    }
}

fn write_table(
    rows: &[Vec<String>],
    widths: &[usize],
    aligns: &[Align],
    options: &Options,
) -> Result<(), FmtError> {
    let style = if options.ascii {
        BorderStyle::Ascii
    } else {
        BorderStyle::Unicode
    };
    let gap = options.gap.unwrap_or(DEFAULT_GAP);
    let mut sink = util::LineSink::new();

    if options.border {
        sink.line(&border_rule(style, widths, RulePart::Top))?;
    }
    for (index, row) in rows.iter().enumerate() {
        let line = if options.border {
            border_row(style, row, widths, aligns)?
        } else {
            plain_row(row, widths, aligns, gap)?
        };
        sink.line(&line)?;
        if options.header && index == 0 && rows.len() > 1 {
            let rule = if options.border {
                border_rule(style, widths, RulePart::Middle)
            } else {
                plain_rule(style, widths, gap)
            };
            sink.line(&rule)?;
        }
    }
    if options.border {
        sink.line(&border_rule(style, widths, RulePart::Bottom))?;
    }
    sink.finish()
}

fn border_rule(style: BorderStyle, widths: &[usize], part: RulePart) -> String {
    let (left, middle, right) = border_edges(style, part);
    let horizontal = border_horizontal(style);
    let mut line = String::new();
    line.push(left);
    for (index, width) in widths.iter().enumerate() {
        if index > 0 {
            line.push(middle);
        }
        line.extend(std::iter::repeat_n(horizontal, width + 2));
    }
    line.push(right);
    line
}

fn border_row(
    style: BorderStyle,
    row: &[String],
    widths: &[usize],
    aligns: &[Align],
) -> Result<String, FmtError> {
    let vertical = border_vertical(style);
    let mut line = String::new();
    line.push(vertical);
    for (index, width) in widths.iter().enumerate() {
        let cell = row.get(index).map(String::as_str).unwrap_or("");
        line.push(' ');
        line.push_str(&util::pad_text(cell, *width, aligns[index], " ")?);
        line.push(' ');
        line.push(vertical);
    }
    Ok(line)
}

fn plain_row(
    row: &[String],
    widths: &[usize],
    aligns: &[Align],
    gap: usize,
) -> Result<String, FmtError> {
    let display_len = row
        .iter()
        .rposition(|cell| !cell.is_empty())
        .map_or(1, |index| index + 1)
        .min(widths.len());
    let mut line = String::new();
    for index in 0..display_len {
        if index > 0 {
            push_spaces(&mut line, gap);
        }
        let cell = row.get(index).map(String::as_str).unwrap_or("");
        if index + 1 == display_len {
            push_spaces(
                &mut line,
                leading_padding(cell, widths[index], aligns[index]),
            );
            line.push_str(cell);
        } else {
            line.push_str(&util::pad_text(cell, widths[index], aligns[index], " ")?);
        }
    }
    Ok(line)
}

fn plain_rule(style: BorderStyle, widths: &[usize], gap: usize) -> String {
    let horizontal = border_horizontal(style);
    let mut line = String::new();
    for (index, width) in widths.iter().enumerate() {
        if index > 0 {
            push_spaces(&mut line, gap);
        }
        line.extend(std::iter::repeat_n(horizontal, *width));
    }
    line.trim_end().to_string()
}

fn leading_padding(cell: &str, width: usize, align: Align) -> usize {
    let padding = width.saturating_sub(util::display_width(cell));
    match align {
        Align::Left => 0,
        Align::Right => padding,
        Align::Center => padding / 2,
    }
}

fn push_spaces(target: &mut String, count: usize) {
    target.extend(std::iter::repeat_n(' ', count));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn row(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    fn default_options() -> Options {
        parse_options(&[]).unwrap().0
    }

    #[test]
    fn defaults_use_tabs_and_two_space_gaps() {
        let (options, operands) = parse_options(&args(&["a\tb"])).unwrap();
        assert_eq!(options.separator, "\t");
        assert!(!options.whitespace);
        assert_eq!(options.gap, None);
        assert!(options.align.is_empty());
        assert_eq!(operands, vec!["a\tb".to_string()]);
    }

    #[test]
    fn separator_escapes_are_decoded() {
        assert_eq!(decode_separator("\\t").unwrap(), "\t");
        assert_eq!(decode_separator("\\n").unwrap(), "\n");
        assert_eq!(decode_separator("\\r").unwrap(), "\r");
        assert_eq!(decode_separator("\\\\").unwrap(), "\\");
        assert_eq!(decode_separator("\\x2c").unwrap(), ",");
        assert_eq!(decode_separator("|").unwrap(), "|");
        assert_eq!(decode_separator("\t").unwrap(), "\t");
    }

    #[test]
    fn invalid_separators_are_usage_errors() {
        for value in ["", "\\", "\\q", "\\x2", "\\xGG"] {
            let error = decode_separator(value).unwrap_err();
            assert_eq!(error.code, 2, "{value}");
        }
    }

    #[test]
    fn options_are_parsed_after_operands() {
        let arguments = args(&[
            "a,b", "c,d", "--sep", ",", "--gap", "1", "--align", "l,r", "--trim", "--header",
            "--ascii",
        ]);
        let (options, operands) = parse_options(&arguments).unwrap();
        assert_eq!(options.separator, ",");
        assert_eq!(options.gap, Some(1));
        assert_eq!(options.align, vec![AlignSpec::Left, AlignSpec::Right]);
        assert!(options.trim);
        assert!(options.header);
        assert!(!options.border);
        assert!(options.ascii);
        assert_eq!(operands, vec!["a,b".to_string(), "c,d".to_string()]);
    }

    #[test]
    fn conflicting_options_are_usage_errors() {
        for arguments in [
            args(&["--sep", ",", "--ws"]),
            args(&["--ws", "--sep", ","]),
            args(&["--border", "--gap", "1"]),
            args(&["--bogus"]),
        ] {
            assert_eq!(parse_options(&arguments).unwrap_err().code, 2);
        }
    }

    #[test]
    fn alignment_specs_accept_short_and_long_names() {
        assert_eq!(
            parse_alignment("l,r,auto").unwrap(),
            vec![AlignSpec::Left, AlignSpec::Right, AlignSpec::Auto]
        );
        assert_eq!(
            parse_alignment("left, center, c").unwrap(),
            vec![AlignSpec::Left, AlignSpec::Center, AlignSpec::Center]
        );
        for value in ["", "l,,r", "left,up"] {
            assert_eq!(parse_alignment(value).unwrap_err().code, 2, "{value}");
        }
    }

    #[test]
    fn literal_separators_preserve_empty_fields() {
        let mut options = default_options();
        options.separator = ",".to_string();
        assert_eq!(
            split_row("a,,c,", &options),
            vec![
                "a".to_string(),
                String::new(),
                "c".to_string(),
                String::new()
            ]
        );
    }

    #[test]
    fn whitespace_splitting_collapses_runs() {
        let (mut options, _) = parse_options(&args(&["--ws"])).unwrap();
        assert_eq!(
            split_row("  a\t\tb  c  ", &options),
            vec!["a".to_string(), "b".to_string(), "c".to_string()]
        );
        options.trim = true;
        assert_eq!(
            split_row("  a\t b ", &options),
            vec!["a".to_string(), "b".to_string()]
        );
    }

    #[test]
    fn trimming_removes_whitespace_around_cells() {
        let (mut options, _) = parse_options(&args(&[])).unwrap();
        options.trim = true;
        assert_eq!(
            split_row(" a \t b ", &options),
            vec!["a".to_string(), "b".to_string()]
        );
        options.trim = false;
        assert_eq!(
            split_row(" a \t b ", &options),
            vec![" a ".to_string(), " b ".to_string()]
        );
    }

    #[test]
    fn row_splitting_stops_after_the_column_limit() {
        let (mut options, _) = parse_options(&args(&[])).unwrap();
        let cells = vec!["x"; MAX_TABLE_COLUMNS + 10];
        assert_eq!(
            split_row(&cells.join("\t"), &options).len(),
            MAX_TABLE_COLUMNS + 1
        );

        options.whitespace = true;
        assert_eq!(
            split_row(&cells.join(" "), &options).len(),
            MAX_TABLE_COLUMNS + 1
        );
    }

    #[test]
    fn widths_use_display_columns() {
        let rows = vec![row(&["日本"]), row(&["abc"])];
        assert_eq!(column_widths(&rows, 1), vec![4]);
    }

    #[test]
    fn auto_alignment_detects_numeric_columns() {
        let rows = vec![
            row(&["name", "size"]),
            row(&["foo", "2"]),
            row(&["bar", "-10.5"]),
        ];
        assert!(numeric_column(&rows, 1, true));
        assert!(!numeric_column(&rows, 0, true));
        assert!(!numeric_column(&[row(&["1"]), row(&["x"])], 0, false));
        assert!(!numeric_column(&[row(&[""])], 0, false));
    }

    #[test]
    fn auto_alignment_is_resolved_per_column() {
        let rows = vec![
            row(&["name", "size"]),
            row(&["foo", "2"]),
            row(&["barbar", "10"]),
        ];
        let (options, _) = parse_options(&args(&["--header", "--align", "l,auto"])).unwrap();
        let aligns = resolve_alignments(&rows, 2, &options);
        assert_eq!(aligns, vec![Align::Left, Align::Right]);
    }

    #[test]
    fn plain_rows_pad_interior_columns_and_trim_the_last() {
        let widths = [5, 3];
        let aligns = [Align::Left, Align::Left];
        assert_eq!(
            plain_row(&row(&["a", "b"]), &widths, &aligns, 2).unwrap(),
            "a      b"
        );
        assert_eq!(
            plain_row(&row(&["a", ""]), &widths, &aligns, 2).unwrap(),
            "a"
        );
        assert_eq!(
            plain_row(&row(&["a", "", "c"]), &[1, 1, 1], &[Align::Left; 3], 2).unwrap(),
            "a     c"
        );
    }

    #[test]
    fn right_alignment_pads_the_last_column_on_the_left() {
        let widths = [5, 3];
        let aligns = [Align::Left, Align::Right];
        assert_eq!(
            plain_row(&row(&["a", "b"]), &widths, &aligns, 2).unwrap(),
            "a        b"
        );
    }

    #[test]
    fn border_rows_and_rules_use_display_widths() {
        let widths = [3, 2];
        let aligns = [Align::Left; 2];
        assert_eq!(
            border_row(BorderStyle::Unicode, &row(&["a", "bb"]), &widths, &aligns).unwrap(),
            "│ a   │ bb │"
        );
        assert_eq!(
            border_rule(BorderStyle::Unicode, &widths, RulePart::Top),
            "┌─────┬────┐"
        );
        assert_eq!(
            border_rule(BorderStyle::Ascii, &widths, RulePart::Middle),
            "+-----+----+"
        );
        assert_eq!(
            border_row(BorderStyle::Ascii, &row(&["日本", "x"]), &[4, 2], &aligns).unwrap(),
            "| 日本 | x  |"
        );
    }

    #[test]
    fn header_rules_match_the_plain_columns() {
        assert_eq!(plain_rule(BorderStyle::Unicode, &[3, 2], 2), "───  ──");
        assert_eq!(plain_rule(BorderStyle::Ascii, &[3, 2], 2), "---  --");
    }

    #[test]
    fn output_size_estimation_covers_plain_and_bordered_tables() {
        let rows = vec![row(&["a", "bb"]), row(&["ccc", "d"])];
        let widths = [3, 2];

        let (mut options, _) = parse_options(&args(&[])).unwrap();
        assert_eq!(estimate_output_bytes(&rows, &widths, &options), Some(16));

        options.border = true;
        assert_eq!(estimate_output_bytes(&rows, &widths, &options), Some(112));

        options.header = true;
        assert_eq!(estimate_output_bytes(&rows, &widths, &options), Some(149));
    }

    #[test]
    fn output_size_estimation_counts_utf8_bytes() {
        let rows = vec![row(&["日"])];
        let (options, _) = parse_options(&args(&[])).unwrap();
        assert_eq!(estimate_output_bytes(&rows, &[2], &options), Some(4));

        let (options, _) = parse_options(&args(&["--border", "--ascii"])).unwrap();
        assert_eq!(estimate_output_bytes(&rows, &[2], &options), Some(22));
    }

    #[test]
    fn oversized_output_is_rejected_before_writing() {
        let rows = vec![row(&["x"])];
        let options = default_options();
        assert!(check_output_size(&rows, &[MAX_TABLE_OUTPUT_BYTES + 1], &options).is_err());
        assert!(check_output_size(&rows, &[usize::MAX], &options).is_err());
        assert!(check_output_size(&rows, &[1], &options).is_ok());
    }
}
