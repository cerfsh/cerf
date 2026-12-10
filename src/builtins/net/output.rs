use reqwest::Response;
use std::io;
use std::path::Path;
use std::time::Duration;
use tokio::io::{AsyncWrite, AsyncWriteExt};

#[derive(Debug)]
pub enum OutputError {
    BrokenPipe,
    Message(String),
}

impl OutputError {
    pub fn message(message: impl Into<String>) -> Self {
        Self::Message(message.into())
    }
}

impl From<io::Error> for OutputError {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::BrokenPipe {
            Self::BrokenPipe
        } else {
            Self::Message(error.to_string())
        }
    }
}

/// Write an optional prefix followed by the response body to standard output
/// or to PATH. File output is written through a temporary file and renamed
/// into place, except for destinations that must not be replaced by a rename.
pub async fn write_response(
    response: &mut Response,
    output: Option<&Path>,
    prefix: &[u8],
    include_body: bool,
    read_timeout: Duration,
) -> Result<(), OutputError> {
    match output {
        Some(path) if path.as_os_str() != "-" => {
            write_file(response, path, prefix, include_body, read_timeout).await
        }
        _ => {
            let mut stdout = tokio::io::stdout();
            stdout.write_all(prefix).await?;
            if include_body {
                copy_response(response, &mut stdout, read_timeout).await?;
            }
            stdout.flush().await?;
            Ok(())
        }
    }
}

async fn write_file(
    response: &mut Response,
    path: &Path,
    prefix: &[u8],
    include_body: bool,
    read_timeout: Duration,
) -> Result<(), OutputError> {
    // Renaming a temporary file over a device, FIFO, or symlink would replace
    // the node instead of writing through it. Stream directly in that case.
    if is_special_destination(path) {
        return write_file_direct(response, path, prefix, include_body, read_timeout).await;
    }

    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    let temporary = tempfile::NamedTempFile::new_in(parent).map_err(|error| {
        OutputError::message(format!(
            "cannot create temporary file in {}: {}",
            parent.display(),
            error
        ))
    })?;
    let file = temporary.reopen().map_err(|error| {
        OutputError::message(format!("cannot open temporary output file: {}", error))
    })?;
    let mut file = tokio::fs::File::from_std(file);

    file.write_all(prefix).await?;
    if include_body {
        copy_response(response, &mut file, read_timeout).await?;
    }
    file.flush().await?;
    file.sync_all().await?;
    drop(file);

    temporary.persist(path).map_err(|error| {
        OutputError::message(format!(
            "cannot replace {}: {}",
            path.display(),
            error.error
        ))
    })?;
    Ok(())
}

/// True for destinations that must not be replaced by a rename: symlinks,
/// character/block devices, FIFOs, sockets, and other non-regular entries.
fn is_special_destination(path: &Path) -> bool {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) => metadata.file_type().is_symlink() || !metadata.file_type().is_file(),
        Err(_) => false,
    }
}

async fn write_file_direct(
    response: &mut Response,
    path: &Path,
    prefix: &[u8],
    include_body: bool,
    read_timeout: Duration,
) -> Result<(), OutputError> {
    let mut file = tokio::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(path)
        .await
        .map_err(|error| {
            OutputError::message(format!("cannot open {}: {}", path.display(), error))
        })?;

    file.write_all(prefix).await?;
    if include_body {
        copy_response(response, &mut file, read_timeout).await?;
    }
    file.flush().await?;
    Ok(())
}

async fn copy_response<W: AsyncWrite + Unpin>(
    response: &mut Response,
    writer: &mut W,
    read_timeout: Duration,
) -> Result<(), OutputError> {
    loop {
        let chunk = match tokio::time::timeout(read_timeout, response.chunk()).await {
            Ok(chunk) => chunk.map_err(|error| {
                OutputError::message(format!("could not read response: {}", error.without_url()))
            })?,
            Err(_) => {
                return Err(OutputError::message(format!(
                    "response timed out after {} seconds",
                    read_timeout.as_secs()
                )));
            }
        };
        let Some(chunk) = chunk else {
            break;
        };
        writer.write_all(&chunk).await?;
    }
    Ok(())
}
