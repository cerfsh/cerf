use std::io::{self, BufRead, Read, Seek, SeekFrom};

/// Standard input read through its own descriptor.
///
/// `io::stdin()` keeps one process-wide buffer that outlives descriptor
/// redirection: a command that reads ahead from a temporary redirect would
/// leave those bytes for the next command to consume from a different source.
/// Read files and pipes through a copy of the descriptor to avoid that buffer.
pub struct Stdin(std::fs::File);

impl Stdin {
    pub fn open() -> io::Result<Self> {
        stdin_file().map(Self)
    }

    /// Read with command-local buffering, keeping unread data available to
    /// later commands even if this one stops early.
    pub fn with_buffer<T>(&mut self, read: impl FnOnce(&mut dyn BufRead) -> T) -> T {
        #[cfg(windows)]
        if self.is_console() {
            // Rust decodes console input from UTF-16. All in-process readers
            // share that console buffer and bypass it for non-console input.
            return read(&mut io::stdin().lock());
        }

        let seekable = self.is_seekable();
        let mut reader = if seekable {
            io::BufReader::new(&mut self.0)
        } else {
            // A pipe cannot rewind, so line reads must not read ahead.
            io::BufReader::with_capacity(1, &mut self.0)
        };
        let result = read(&mut reader);
        let unread = reader.buffer().len();
        if seekable && unread > 0 {
            let _ = reader.get_mut().seek(SeekFrom::Current(-(unread as i64)));
        }
        result
    }

    /// Whether unread bytes can be given back after a read-ahead.
    #[cfg(unix)]
    fn is_seekable(&mut self) -> bool {
        self.0.stream_position().is_ok()
    }

    /// Only regular files can rewind. Windows reports some pipes as seekable,
    /// so ask the handle type instead of trying to seek.
    #[cfg(windows)]
    fn is_seekable(&mut self) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};

        let handle = self.0.as_raw_handle() as _;
        // SAFETY: The handle is borrowed from an open file.
        unsafe { GetFileType(handle) == FILE_TYPE_DISK }
    }

    #[cfg(not(any(unix, windows)))]
    fn is_seekable(&mut self) -> bool {
        false
    }

    #[cfg(windows)]
    fn is_console(&self) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::System::Console::GetConsoleMode;

        let mut mode = 0;
        // SAFETY: The handle is borrowed from an open file and mode is writable.
        unsafe { GetConsoleMode(self.0.as_raw_handle(), &mut mode) != 0 }
    }

    /// Read one line, including its terminating newline, without reading
    /// ahead. This keeps later commands on the same descriptor from losing
    /// bytes that belong to them. Interrupted reads are retried like the
    /// buffered line reader does.
    pub fn read_line(&mut self, line: &mut String) -> io::Result<usize> {
        #[cfg(windows)]
        if self.is_console() {
            return io::stdin().lock().read_line(line);
        }

        read_line_unbuffered(&mut self.0, line)
    }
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
