use super::error::Error;
use std::io::{Read, Write};

/// Read the one input document. No operand and `-` both mean standard input.
pub fn read_input(file: Option<&str>) -> Result<Vec<u8>, Error> {
    match file {
        None => read_stdin(),
        Some(source) => read_source(source),
    }
}

/// Read a named layer. `-` means standard input.
pub fn read_source(source: &str) -> Result<Vec<u8>, Error> {
    if source == "-" {
        return read_stdin();
    }
    std::fs::read(source).map_err(|error| Error::io(format!("cannot read {source:?}: {error}")))
}

fn read_stdin() -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    std::io::stdin()
        .lock()
        .read_to_end(&mut bytes)
        .map_err(|error| Error::io(format!("cannot read standard input: {error}")))?;
    Ok(bytes)
}

/// Write one fully prepared result. A closed downstream pipe is an ordinary
/// way for a filter to stop, not a diagnostic worth printing.
pub fn write_output(bytes: &[u8]) -> Result<(), Error> {
    match std::io::stdout().lock().write_all(bytes) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::BrokenPipe => Ok(()),
        Err(error) => Err(Error::io(format!("cannot write standard output: {error}"))),
    }
}
