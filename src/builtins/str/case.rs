use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "str.case",
    description: "Convert strings between letter cases.",
    usage: "str.case STYLE [STRING...]\n\nConvert each input to STYLE, one of: lower, upper, title, snake,\nkebab, camel, pascal, constant, or dot. With no STRING, read standard\ninput line by line.",
    run: runner,
};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Style {
    Lower,
    Upper,
    Title,
    Snake,
    Kebab,
    Camel,
    Pascal,
    Constant,
    Dot,
}

impl Style {
    fn parse(value: &str) -> Result<Self, StrError> {
        match value.to_ascii_lowercase().as_str() {
            "lower" => Ok(Self::Lower),
            "upper" => Ok(Self::Upper),
            "title" => Ok(Self::Title),
            "snake" => Ok(Self::Snake),
            "kebab" => Ok(Self::Kebab),
            "camel" => Ok(Self::Camel),
            "pascal" => Ok(Self::Pascal),
            "constant" => Ok(Self::Constant),
            "dot" => Ok(Self::Dot),
            _ => Err(StrError::usage(format!("unknown style: {}", value))),
        }
    }
}

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, convert_args(args))
}

pub(crate) fn convert_args(args: &[String]) -> util::Outcome {
    let mut positionals = Vec::new();
    let mut index = 0;
    let mut parse_options = true;
    while index < args.len() {
        let argument = args[index].as_str();
        if parse_options && argument == "--" {
            parse_options = false;
        } else if parse_options && argument.starts_with('-') && argument != "-" {
            return Err(StrError::usage(format!("unknown option: {}", argument)));
        } else {
            positionals.push(argument.to_string());
        }
        index += 1;
    }

    let Some(style) = positionals.first() else {
        return Err(StrError::usage("missing STYLE"));
    };
    let style = Style::parse(style)?;
    util::map_inputs(&positionals[1..], |input| Ok(convert(input, style)))?;
    Ok(0)
}

fn convert(input: &str, style: Style) -> String {
    match style {
        Style::Lower => input.to_lowercase(),
        Style::Upper => input.to_uppercase(),
        Style::Title => title(input),
        Style::Snake => join_words(input, "_"),
        Style::Kebab => join_words(input, "-"),
        Style::Camel => {
            let mut words = words(input).into_iter();
            let Some(first) = words.next() else {
                return String::new();
            };
            let mut result = first.to_lowercase();
            for word in words {
                result.push_str(&capitalize(&word));
            }
            result
        }
        Style::Pascal => words(input)
            .iter()
            .map(|word| capitalize(word))
            .collect::<String>(),
        Style::Constant => join_words(input, "_").to_uppercase(),
        Style::Dot => join_words(input, "."),
    }
}

fn title(input: &str) -> String {
    let mut result = String::with_capacity(input.len());
    let mut at_word_start = true;
    for character in input.chars() {
        if character.is_alphanumeric() {
            if at_word_start {
                result.extend(character.to_uppercase());
                at_word_start = false;
            } else {
                result.extend(character.to_lowercase());
            }
        } else {
            result.push(character);
            at_word_start = true;
        }
    }
    result
}

fn join_words(input: &str, separator: &str) -> String {
    words(input)
        .iter()
        .map(|word| word.to_lowercase())
        .collect::<Vec<_>>()
        .join(separator)
}

fn capitalize(word: &str) -> String {
    let mut characters = word.chars();
    let Some(first) = characters.next() else {
        return String::new();
    };
    first
        .to_uppercase()
        .chain(characters.as_str().to_lowercase().chars())
        .collect()
}

/// Split on non-alphanumeric characters, lower-to-upper transitions, and the
/// end of an acronym before a capitalized word (`HTTPServer`).
fn words(input: &str) -> Vec<String> {
    let characters: Vec<char> = input.chars().collect();
    let mut result = Vec::new();
    let mut current = String::new();
    let mut previous_lower_or_digit = false;

    for (index, &character) in characters.iter().enumerate() {
        if !character.is_alphanumeric() {
            if !current.is_empty() {
                result.push(std::mem::take(&mut current));
            }
            previous_lower_or_digit = false;
            continue;
        }

        let next_is_lower = characters
            .get(index + 1)
            .is_some_and(|next| next.is_lowercase());
        let boundary = !current.is_empty()
            && character.is_uppercase()
            && (previous_lower_or_digit || next_is_lower);
        if boundary {
            result.push(std::mem::take(&mut current));
        }

        current.push(character);
        previous_lower_or_digit = character.is_lowercase() || character.is_numeric();
    }

    if !current.is_empty() {
        result.push(current);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn lower_and_upper_convert_the_whole_input() {
        assert_eq!(convert("Héllo World", Style::Lower), "héllo world");
        assert_eq!(convert("héllo", Style::Upper), "HÉLLO");
    }

    #[test]
    fn snake_and_kebab_join_words() {
        assert_eq!(convert("HelloWorld", Style::Snake), "hello_world");
        assert_eq!(convert("HTTPServer", Style::Kebab), "http-server");
        assert_eq!(convert("Hello, world!", Style::Snake), "hello_world");
    }

    #[test]
    fn camel_and_pascal_capitalize_words() {
        assert_eq!(convert("hello_world", Style::Camel), "helloWorld");
        assert_eq!(convert("hello-world", Style::Pascal), "HelloWorld");
        assert_eq!(convert("HTTPServer", Style::Camel), "httpServer");
    }

    #[test]
    fn constant_and_dot_join_words() {
        assert_eq!(convert("Hello World", Style::Constant), "HELLO_WORLD");
        assert_eq!(convert("HTTPServer", Style::Dot), "http.server");
    }

    #[test]
    fn title_preserves_separators() {
        assert_eq!(convert("hello-world", Style::Title), "Hello-World");
        assert_eq!(convert("hELLO wORLD", Style::Title), "Hello World");
    }

    #[test]
    fn empty_input_stays_empty() {
        for style in [
            Style::Lower,
            Style::Upper,
            Style::Title,
            Style::Snake,
            Style::Kebab,
            Style::Camel,
            Style::Pascal,
            Style::Constant,
            Style::Dot,
        ] {
            assert_eq!(convert("", style), "");
        }
    }

    #[test]
    fn unknown_styles_are_usage_errors() {
        let error = convert_args(&args(&["shout", "x"])).unwrap_err();
        assert_eq!(error.code, 2);
    }

    #[test]
    fn missing_style_is_a_usage_error() {
        assert_eq!(convert_args(&args(&[])).unwrap_err().code, 2);
    }
}
