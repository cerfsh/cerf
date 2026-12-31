use crate::builtins::registry::CommandInfo;
use crate::builtins::stdin::Stdin;
use crate::engine::state::{ExecutionResult, ShellState};
use std::io::Write;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "io.read",
    description: "Read a line from the standard input and split it into fields.",
    usage: "io.read [-prs] [-a array] [-d delim] [-i text] [-n nchars] [-N nchars] [-t timeout] [-u fd] [name ...]\n\nRead a line from the standard input and split it into fields.",
    run: read_runner,
};

pub fn read_runner(args: &[String], state: &mut ShellState) -> (ExecutionResult, i32) {
    match run(args, state) {
        Ok(()) => (ExecutionResult::KeepRunning, 0),
        Err(e) => {
            if !e.is_empty() {
                errln!("cerf: read: {}", e);
            }
            (ExecutionResult::KeepRunning, 1)
        }
    }
}

pub fn run(args: &[String], state: &mut ShellState) -> Result<(), String> {
    let mut raw_mode = false;
    let mut prompt = None;
    let mut var_names = Vec::new();

    let mut i = 0;
    while i < args.len() {
        if args[i] == "-r" {
            raw_mode = true;
        } else if args[i] == "-s" {
            // Silently ignoring -s for now to keep basic scripts working
        } else if args[i] == "-p" {
            if i + 1 < args.len() {
                prompt = Some(args[i + 1].clone());
                i += 1;
            } else {
                return Err("read: -p requires an argument".to_string());
            }
        } else if args[i].starts_with('-') {
            return Err(format!("read: invalid option {}", args[i]));
        } else {
            var_names.extend_from_slice(&args[i..]);
            break;
        }
        i += 1;
    }

    if var_names.is_empty() {
        var_names.push("REPLY".to_string());
    }

    if let Some(p) = prompt {
        let stdout = std::io::stdout();
        let mut out = stdout.lock();
        let result = std::io::Write::write_all(&mut out, p.as_bytes()).and_then(|()| out.flush());
        if let Err(error) = result
            && error.kind() != std::io::ErrorKind::BrokenPipe
        {
            return Err(format!("write error: {}", error));
        }
    }

    // Read through the descriptor one line at a time without buffering
    // read-ahead, so a following command sees the lines this one did not use.
    let mut handle = match Stdin::open() {
        Ok(handle) => handle,
        Err(error) => return Err(format!("read error: {}", error)),
    };
    let mut line = String::new();

    match handle.read_line(&mut line) {
        Ok(0) => {
            return Err(String::new()); // EOF silently
        }
        Ok(_) => {}
        Err(e) => {
            return Err(format!("read error: {}", e));
        }
    }

    while line.ends_with('\n') || line.ends_with('\r') {
        line.pop();
    }

    let mut final_line = line;
    if !raw_mode {
        while final_line.ends_with('\\') {
            final_line.pop(); // Remove backslash
            let mut next_line = String::new();
            match handle.read_line(&mut next_line) {
                Ok(0) => break,
                Ok(_) => {
                    while next_line.ends_with('\n') || next_line.ends_with('\r') {
                        next_line.pop();
                    }
                    final_line.push_str(&next_line);
                }
                Err(e) => return Err(format!("read error: {}", e)),
            }
        }
    }

    let default_ifs = String::from(" \t\n");
    let ifs = state.get_var_string("IFS").unwrap_or(default_ifs);
    let mut remaining = final_line.as_str();

    for (i, var_name) in var_names.iter().enumerate() {
        let val = if i == var_names.len() - 1 {
            if ifs == " \t\n" {
                remaining.trim_start()
            } else {
                remaining
            }
        } else if ifs == " \t\n" {
            remaining = remaining.trim_start();
            if let Some(pos) = remaining.find(|c: char| c.is_whitespace()) {
                let word = &remaining[..pos];
                remaining = &remaining[pos..];
                word
            } else {
                let word = remaining;
                remaining = "";
                word
            }
        } else if let Some(pos) = remaining.find(|c| ifs.contains(c)) {
            let word = &remaining[..pos];
            // `pos` is a byte offset at a char boundary; advance by the
            // delimiter's UTF-8 width, not by one byte, or a multi-byte IFS
            // character panics when slicing.
            let delimiter_len = remaining[pos..].chars().next().map_or(1, char::len_utf8);
            remaining = &remaining[pos + delimiter_len..];
            word
        } else {
            let word = remaining;
            remaining = "";
            word
        };

        // Keep the export attribute of the variable being read, or the
        // environment stops updating on the next plain assignment.
        let exported = state.get_var(var_name).is_some_and(|v| v.exported);
        let mut read_var = crate::engine::state::Variable::new_string(val.to_string());
        read_var.exported = exported;
        state.set_var(var_name, read_var);
        // Sync the environment only when the variable is exported; mere
        // presence there is not enough (`export F` before `io.read F` leaves
        // the process environment without F, so the read value would desync).
        // NUL bytes cannot be stored in the environment at all. A
        // function-local variable is synced too: popping the function scope
        // restores the saved environment entries, so the read value cannot
        // leak out of the call.
        if exported && !val.contains('\0') {
            let written = std::ffi::OsString::from(val);
            unsafe {
                std::env::set_var(var_name, val);
            }
            state.record_env_write(var_name, state.var_is_local(var_name), Some(written));
        }
    }

    Ok(())
}
