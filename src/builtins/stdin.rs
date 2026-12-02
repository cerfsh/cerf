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
    /// bytes that belong to them.
    pub fn read_line(&mut self, line: &mut String) -> io::Result<usize> {
        let mut bytes = Vec::new();
        let mut byte = [0u8; 1];
        loop {
            let read = self.read(&mut byte)?;
            if read == 0 {
                break;
            }
            bytes.push(byte[0]);
            if byte[0] == b'\n' {
                break;
            }
        }
        let read = bytes.len();
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "invalid UTF-8"))?;
        line.push_str(text);
        Ok(read)
    }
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
