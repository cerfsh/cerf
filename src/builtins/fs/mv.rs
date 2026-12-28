use crate::builtins::registry::CommandInfo;
use crate::engine::path::expand_home;
use crate::engine::state::{ExecutionResult, ShellState};
use std::fs;
use std::path::Path;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fs.mv",
    description: "Move (rename) files.",
    usage: "fs.mv source... destination\n\nMove SOURCE(s) to DEST. With multiple sources, DEST must be a directory.",
    run: runner,
};

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    if args.len() < 2 {
        eprintln!("cerf: fs.mv: missing file operand");
        return (ExecutionResult::KeepRunning, 1);
    }

    let sources = &args[..args.len() - 1];
    let dest_arg = &args[args.len() - 1];
    let dest = expand_home(dest_arg);

    // With multiple sources, destination must be a directory
    if sources.len() > 1 && !dest.is_dir() {
        eprintln!("cerf: fs.mv: target '{}' is not a directory", dest_arg);
        return (ExecutionResult::KeepRunning, 1);
    }

    for src_arg in sources {
        let src = expand_home(src_arg);

        // If destination is a directory, move source into it preserving filename
        let final_dest = if dest.is_dir() {
            let filename = match Path::new(&src).file_name() {
                Some(name) => name,
                None => {
                    eprintln!("cerf: fs.mv: cannot determine filename for '{}'", src_arg);
                    return (ExecutionResult::KeepRunning, 1);
                }
            };
            dest.join(filename)
        } else {
            dest.clone()
        };

        if let Err(e) = fs::rename(&src, &final_dest) {
            eprintln!(
                "cerf: fs.mv: cannot move '{}' to '{}': {}",
                src_arg,
                final_dest.display(),
                e
            );
            return (ExecutionResult::KeepRunning, 1);
        }
    }

    (ExecutionResult::KeepRunning, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> i32 {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        runner(&args, &mut ShellState::new()).1
    }

    #[test]
    fn moves_multiple_sources_into_directory() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        let dest = dir.path().join("dest");
        std::fs::write(&a, b"A").expect("write a");
        std::fs::write(&b, b"B").expect("write b");
        std::fs::create_dir(&dest).expect("create dest");
        let a_str = a.to_string_lossy().to_string();
        let b_str = b.to_string_lossy().to_string();
        let dest_str = dest.to_string_lossy().to_string();

        assert_eq!(run(&[&a_str, &b_str, &dest_str]), 0);
        assert_eq!(std::fs::read(dest.join("a.txt")).expect("read a"), b"A");
        assert_eq!(std::fs::read(dest.join("b.txt")).expect("read b"), b"B");
        // originals are gone
        assert!(!a.exists());
        assert!(!b.exists());
    }

    #[test]
    fn rejects_multiple_sources_to_non_directory() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let a = dir.path().join("a.txt");
        let b = dir.path().join("b.txt");
        let dest = dir.path().join("dest.txt");
        std::fs::write(&a, b"A").expect("write a");
        std::fs::write(&b, b"B").expect("write b");
        std::fs::write(&dest, b"D").expect("write dest");
        let a_str = a.to_string_lossy().to_string();
        let b_str = b.to_string_lossy().to_string();
        let dest_str = dest.to_string_lossy().to_string();

        assert_eq!(run(&[&a_str, &b_str, &dest_str]), 1);
        // files are untouched
        assert_eq!(std::fs::read(&a).expect("read a"), b"A");
        assert_eq!(std::fs::read(&b).expect("read b"), b"B");
        assert_eq!(std::fs::read(&dest).expect("read dest"), b"D");
    }

    #[test]
    fn moves_single_file_into_directory() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let src = dir.path().join("src.txt");
        let dest = dir.path().join("dest");
        std::fs::write(&src, b"content").expect("write src");
        std::fs::create_dir(&dest).expect("create dest");
        let src_str = src.to_string_lossy().to_string();
        let dest_str = dest.to_string_lossy().to_string();

        assert_eq!(run(&[&src_str, &dest_str]), 0);
        assert_eq!(
            std::fs::read(dest.join("src.txt")).expect("read moved"),
            b"content"
        );
        assert!(!src.exists());
    }

    #[test]
    fn renames_single_file() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let src = dir.path().join("old.txt");
        let dest = dir.path().join("new.txt");
        std::fs::write(&src, b"content").expect("write src");
        let src_str = src.to_string_lossy().to_string();
        let dest_str = dest.to_string_lossy().to_string();

        assert_eq!(run(&[&src_str, &dest_str]), 0);
        assert_eq!(std::fs::read(&dest).expect("read dest"), b"content");
        assert!(!src.exists());
    }
}
