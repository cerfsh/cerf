use crate::builtins::registry::CommandInfo;
use crate::builtins::stdin::Stdin;
use crate::engine::state::{ExecutionResult, ShellState, Variable};
use std::io::{self, BufRead};

pub const COMMAND_INFO_MAPFILE: CommandInfo = CommandInfo {
    name: "io.mapfile",
    description: "Read lines from standard input into an array variable.",
    usage: "io.mapfile [-t] [array]\n\nRead lines from standard input into an indexed array variable.",
    run: mapfile_runner,
};

pub fn mapfile_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    let mut remove_newline = false;
    let mut array_name = "MAPFILE".to_string();

    let mut i = 0;
    while i < args.len() {
        if args[i] == "-t" {
            remove_newline = true;
            i += 1;
        } else if args[i].starts_with('-') {
            eprintln!("cerf: mapfile: invalid option {}", args[i]);
            return (ExecutionResult::KeepRunning, 1);
        } else {
            array_name = args[i].clone();
            break;
        }
    }

    match Stdin::open()
        .and_then(|mut stdin| stdin.with_buffer(|reader| read_lines(reader, remove_newline)))
    {
        Ok(lines) => {
            state.set_var(&array_name, Variable::new_array(lines));
            (ExecutionResult::KeepRunning, 0)
        }
        Err(error) => {
            eprintln!("cerf: mapfile: read error: {}", error);
            (ExecutionResult::KeepRunning, 1)
        }
    }
}

fn read_lines(reader: &mut dyn BufRead, remove_newline: bool) -> io::Result<Vec<String>> {
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 {
            return Ok(lines);
        }
        if remove_newline {
            while line.ends_with('\n') || line.ends_with('\r') {
                line.pop();
            }
        }
        lines.push(line);
    }
}
