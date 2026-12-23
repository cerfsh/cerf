use super::error::Error;
use std::io::Read;

/// Read the one input document. No operand and `-` both mean standard input.
pub fn read_input(file: Option<&str>) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    match file {
        None | Some("-") => {
            std::io::stdin()
                .lock()
                .read_to_end(&mut bytes)
                .map_err(|error| Error::io(format!("cannot read standard input: {error}")))?;
        }
        Some(path) => {
            bytes = std::fs::read(path)
                .map_err(|error| Error::io(format!("cannot read {path:?}: {error}")))?;
        }
    }
    Ok(bytes)
}
