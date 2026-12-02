use crate::builtins::registry::CommandInfo;
use crate::builtins::str::util::{self, StrError};
use crate::engine::state::{ExecutionResult, ShellState};

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "str.join",
    description: "Join strings with a separator.",
    usage: "str.join SEP [STRING...]\n\nPrint all inputs joined by SEP on one line. With no STRING, read\nstandard input and join its lines.",
    run: runner,
};

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    util::report(COMMAND_INFO.name, join(args))
}

fn join(args: &[String]) -> util::Outcome {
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

    let Some(separator) = positionals.first() else {
        return Err(StrError::usage("missing SEP"));
    };
    let inputs = util::read_inputs(&positionals[1..])?;
    let joined = join_inputs(&inputs, separator);
    util::write_lines([joined])?;
    Ok(0)
}

fn join_inputs(inputs: &[String], separator: &str) -> String {
    inputs.join(separator)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joins_operands() {
        let inputs = ["a".to_string(), "b".to_string(), "c".to_string()];
        assert_eq!(join_inputs(&inputs, "-"), "a-b-c");
    }

    #[test]
    fn an_empty_separator_concatenates() {
        let inputs = ["a".to_string(), "b".to_string()];
        assert_eq!(join_inputs(&inputs, ""), "ab");
    }

    fn args(values: &[&str]) -> Vec<String> {
        values.iter().map(|value| value.to_string()).collect()
    }

    #[test]
    fn missing_separator_is_a_usage_error() {
        assert_eq!(join(&args(&[])).unwrap_err().code, 2);
    }
}
