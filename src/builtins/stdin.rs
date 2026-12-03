use std::cell::RefCell;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Seek, SeekFrom};
use std::rc::Rc;

type PipeReader = Rc<RefCell<BufReader<File>>>;

thread_local! {
    static PIPE_INPUT: RefCell<Option<PipeReader>> = const { RefCell::new(None) };
}

/// Run a direct builtin with the private read end of a pipeline. The reader
/// lives for the whole invocation, including when the builtin reopens stdin.
/// When the builtin exits there is no other reader to hand the pipe back to.
pub fn with_private_pipe<T>(run: impl FnOnce() -> T) -> T {
    let pipe = stdin_file()
        .ok()
        .map(|file| Rc::new(RefCell::new(BufReader::new(file))));
    let previous = PIPE_INPUT.replace(pipe);
    let result = run();
    PIPE_INPUT.replace(previous);
    result
}

/// Standard input read through its own descriptor.
///
/// `io::stdin()` keeps one process-wide buffer that outlives descriptor
/// redirection: a command that reads ahead from a temporary redirect would
/// leave those bytes for the next command to consume from a different source.
/// Read files and pipes through a copy of the descriptor to avoid that buffer.
pub struct Stdin(Input);

enum Input {
    Descriptor(File),
    PrivatePipe(PipeReader),
}

impl Stdin {
    pub fn open() -> io::Result<Self> {
        let input = match PIPE_INPUT.with_borrow(Clone::clone) {
            Some(pipe) => Input::PrivatePipe(pipe),
            None => Input::Descriptor(stdin_file()?),
        };
        Ok(Self(input))
    }

    /// Read with command-local buffering, keeping unread data available to
    /// later commands even if this one stops early.
    pub fn with_buffer<T>(&mut self, read: impl FnOnce(&mut dyn BufRead) -> T) -> T {
        let file = match &mut self.0 {
            Input::Descriptor(file) => file,
            Input::PrivatePipe(pipe) => return read(&mut *pipe.borrow_mut()),
        };

        #[cfg(windows)]
        if is_console(file) {
            // Rust decodes console input from UTF-16. All in-process readers
            // share that console buffer and bypass it for non-console input.
            return read(&mut io::stdin().lock());
        }

        let seekable = is_seekable(file);
        let mut reader = if seekable {
            BufReader::new(file)
        } else {
            // A pipe cannot rewind, so line reads must not read ahead.
            BufReader::with_capacity(1, file)
        };
        let result = read(&mut reader);
        let unread = reader.buffer().len();
        if seekable && unread > 0 {
            let _ = reader.get_mut().seek(SeekFrom::Current(-(unread as i64)));
        }
        result
    }

    /// Read one line, including its terminating newline. Avoid read-ahead on
    /// shared descriptors so a later command can read from the same source.
    pub fn read_line(&mut self, line: &mut String) -> io::Result<usize> {
        let file = match &mut self.0 {
            Input::Descriptor(file) => file,
            Input::PrivatePipe(pipe) => return pipe.borrow_mut().read_line(line),
        };

        #[cfg(windows)]
        if is_console(file) {
            return io::stdin().lock().read_line(line);
        }

        read_line_unbuffered(file, line)
    }
}

/// Whether unread bytes can be given back after a read-ahead.
#[cfg(unix)]
fn is_seekable(file: &mut File) -> bool {
    file.stream_position().is_ok()
}

/// Windows reports some pipes as seekable, so ask the handle type instead.
#[cfg(windows)]
fn is_seekable(file: &mut File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};

    // SAFETY: The handle is borrowed from an open file.
    unsafe { GetFileType(file.as_raw_handle()) == FILE_TYPE_DISK }
}

#[cfg(not(any(unix, windows)))]
fn is_seekable(_: &mut File) -> bool {
    false
}

#[cfg(windows)]
fn is_console(file: &File) -> bool {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Console::GetConsoleMode;

    let mut mode = 0;
    // SAFETY: The handle is borrowed from an open file and mode is writable.
    unsafe { GetConsoleMode(file.as_raw_handle(), &mut mode) != 0 }
}

fn read_line_unbuffered<R: Read>(source: &mut R, line: &mut String) -> io::Result<usize> {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    loop {
        match source.read(&mut byte) {
            Ok(0) => break,
            Ok(_) => {
                bytes.push(byte[0]);
                if byte[0] == b'\n' {
                    break;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    let read = bytes.len();
    let text = std::str::from_utf8(&bytes)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid UTF-8"))?;
    line.push_str(text);
    Ok(read)
}

#[cfg(unix)]
fn stdin_file() -> io::Result<std::fs::File> {
    use std::os::fd::FromRawFd;

    let stdin = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(0) });
    stdin.try_clone()
}

#[cfg(windows)]
fn stdin_file() -> io::Result<std::fs::File> {
    use std::os::windows::io::FromRawHandle;
    use windows_sys::Win32::System::Console::{GetStdHandle, STD_INPUT_HANDLE};

    let handle = unsafe { GetStdHandle(STD_INPUT_HANDLE) };
    let stdin = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_handle(handle) });
    stdin.try_clone()
}

#[cfg(not(any(unix, windows)))]
fn stdin_file() -> io::Result<std::fs::File> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "standard input is not supported on this platform",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct InterruptOnce<'a> {
        data: &'a [u8],
        interrupted: bool,
    }

    impl Read for InterruptOnce<'_> {
        fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
            if !self.interrupted {
                self.interrupted = true;
                return Err(io::Error::from(io::ErrorKind::Interrupted));
            }
            let len = self.data.len().min(buffer.len());
            buffer[..len].copy_from_slice(&self.data[..len]);
            self.data = &self.data[len..];
            Ok(len)
        }
    }

    #[test]
    fn interrupted_reads_are_retried() {
        let mut source = InterruptOnce {
            data: b"line\nrest",
            interrupted: false,
        };
        let mut line = String::new();
        assert_eq!(read_line_unbuffered(&mut source, &mut line).unwrap(), 5);
        assert_eq!(line, "line\n");

        let mut rest = String::new();
        assert_eq!(read_line_unbuffered(&mut source, &mut rest).unwrap(), 4);
        assert_eq!(rest, "rest");
    }
}
