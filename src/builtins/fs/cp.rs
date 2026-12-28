use crate::builtins::registry::CommandInfo;
use crate::engine::path::expand_home;
use crate::engine::state::{ExecutionResult, ShellState};
use same_file::is_same_file;
use std::fs;
use std::path::Path;

pub const COMMAND_INFO: CommandInfo = CommandInfo {
    name: "fs.cp",
    description: "Copy files and directories.",
    usage: "fs.cp source... destination\n\nCopy SOURCE(s) to DEST. With multiple sources, DEST must be a directory.",
    run: runner,
};

pub fn runner(args: &[String], _state: &mut ShellState) -> (ExecutionResult, i32) {
    if args.len() < 2 {
        eprintln!("cerf: fs.cp: missing file operand");
        return (ExecutionResult::KeepRunning, 1);
    }

    let sources = &args[..args.len() - 1];
    let dest_arg = &args[args.len() - 1];
    let dest = expand_home(dest_arg);

    // With multiple sources, destination must be a directory
    if sources.len() > 1 && !dest.is_dir() {
        eprintln!("cerf: fs.cp: target '{}' is not a directory", dest_arg);
        return (ExecutionResult::KeepRunning, 1);
    }

    for src_arg in sources {
        let src = expand_home(src_arg);

        // If destination is a directory, copy source into it preserving filename
        let final_dest = if dest.is_dir() {
            let filename = match Path::new(&src).file_name() {
                Some(name) => name,
                None => {
                    eprintln!("cerf: fs.cp: cannot determine filename for '{}'", src_arg);
                    return (ExecutionResult::KeepRunning, 1);
                }
            };
            dest.join(filename)
        } else {
            dest.clone()
        };

        // `fs::copy` truncates the destination before reading the source, so a
        // same-file copy (direct, hard link, or symlink) would destroy the source.
        if is_same_file(&src, &final_dest).unwrap_or(false) {
            eprintln!(
                "cerf: fs.cp: '{}' and '{}' are the same file",
                src_arg,
                final_dest.display()
            );
            return (ExecutionResult::KeepRunning, 1);
        }

        if let Err(e) = fs::copy(&src, &final_dest) {
            eprintln!(
                "cerf: fs.cp: cannot copy '{}' to '{}': {}",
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
    fn refuses_to_copy_a_file_onto_itself() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let file = directory.path().join("f");
        std::fs::write(&file, b"important").expect("write file");
        let path = file.to_string_lossy().to_string();

        assert_eq!(run(&[&path, &path]), 1);
        assert_eq!(std::fs::read(&file).expect("read file"), b"important");
    }

    #[test]
    fn refuses_to_copy_over_a_hard_link() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let src = directory.path().join("f");
        let dst = directory.path().join("g");
        std::fs::write(&src, b"important").expect("write file");
        std::fs::hard_link(&src, &dst).expect("create hard link");
        let src = src.to_string_lossy().to_string();
        let dst = dst.to_string_lossy().to_string();

        assert_eq!(run(&[&src, &dst]), 1);
        assert_eq!(std::fs::read(&src).expect("read source"), b"important");
        assert_eq!(std::fs::read(&dst).expect("read link"), b"important");
    }

    #[test]
    fn copies_multiple_sources_into_directory() {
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
        // originals are preserved
        assert_eq!(std::fs::read(&a).expect("read orig a"), b"A");
        assert_eq!(std::fs::read(&b).expect("read orig b"), b"B");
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
    fn copies_single_file_into_directory() {
        let dir = tempfile::tempdir().expect("temporary directory");
        let src = dir.path().join("src.txt");
        let dest = dir.path().join("dest");
        std::fs::write(&src, b"content").expect("write src");
        std::fs::create_dir(&dest).expect("create dest");
        let src_str = src.to_string_lossy().to_string();
        let dest_str = dest.to_string_lossy().to_string();

        assert_eq!(run(&[&src_str, &dest_str]), 0);
        assert_eq!(
            std::fs::read(dest.join("src.txt")).expect("read copied"),
            b"content"
        );
    }
}
