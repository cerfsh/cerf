use std::io::{self, Read, Seek};

/// Standard input read through its own descriptor.
///
/// `io::stdin()` keeps one process-wide buffer that outlives descriptor
/// redirection: a command that reads ahead from a temporary redirect would
/// leave those bytes for the next command to consume from a different source.
/// Reading a copy of the descriptor keeps any read-ahead with this command.
pub struct Stdin(std::fs::File);

impl Stdin {
    pub fn open() -> io::Result<Self> {
        stdin_file().map(Self)
    }

    /// Whether unread bytes can be given back after a read-ahead.
    #[cfg(unix)]
    pub fn is_seekable(&mut self) -> bool {
        self.0.stream_position().is_ok()
    }

    /// Only regular files can rewind. Windows reports some pipes as seekable,
    /// so ask the handle type instead of trying to seek.
    #[cfg(windows)]
    pub fn is_seekable(&mut self) -> bool {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{FILE_TYPE_DISK, GetFileType};

        let handle = self.0.as_raw_handle() as _;
        unsafe { GetFileType(handle) == FILE_TYPE_DISK }
    }

    #[cfg(not(any(unix, windows)))]
    pub fn is_seekable(&mut self) -> bool {
        false
    }

    /// Give read-ahead back to a seekable source so a redirect that stays
    /// open for several commands (`{ …; … } < file`) is not shortened.
    pub fn rewind(&mut self, offset: u64) {
        // Pipes and terminals cannot seek; callers use an unbuffered reader
        // for those so there is nothing to give back.
        let _ = self.0.seek(io::SeekFrom::Current(-(offset as i64)));
    }

    /// Read one line, including its terminating newline, without reading
    /// ahead. This keeps later commands on the same descriptor from losing
    /// bytes that belong to them. Interrupted reads are retried like the
    /// buffered line reader does.
    pub fn read_line(&mut self, line: &mut String) -> io::Result<usize> {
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

impl Read for Stdin {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.0.read(buffer)
    }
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
