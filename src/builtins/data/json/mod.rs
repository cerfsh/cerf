mod del;
mod error;
mod fmt;
mod format;
mod get;
mod has;
mod io;
mod merge;
mod merge_cmd;
mod model;
mod parse;
mod path;
mod set;
mod validate;

use crate::engine::state::ExecutionResult;
use error::Error;
use model::JsonValue;
use parse::{ParseErrorKind, parse_document};

pub fn report(command: &str, outcome: Result<(), Error>) -> (ExecutionResult, i32) {
    match outcome {
        Ok(()) => (ExecutionResult::KeepRunning, 0),
        Err(error) => {
            eprintln!("cerf: {command}: {}", error.message());
            (ExecutionResult::KeepRunning, error.code())
        }
    }
}

pub(crate) fn decode_document(input: &[u8]) -> Result<JsonValue, Error> {
    parse_document(input).map_err(|error| {
        let message = error.describe(input);
        match error.kind {
            ParseErrorKind::Depth => Error::resource(message),
            ParseErrorKind::Syntax | ParseErrorKind::DuplicateKey | ParseErrorKind::Encoding => {
                Error::invalid_json(format!("invalid JSON: {message}"))
            }
        }
    })
}

pub use del::COMMAND_INFO as COMMAND_INFO_DEL;
pub use fmt::COMMAND_INFO as COMMAND_INFO_FMT;
pub use get::COMMAND_INFO as COMMAND_INFO_GET;
pub use has::COMMAND_INFO as COMMAND_INFO_HAS;
pub use merge_cmd::COMMAND_INFO as COMMAND_INFO_MERGE;
pub use set::COMMAND_INFO as COMMAND_INFO_SET;
pub use validate::COMMAND_INFO as COMMAND_INFO_VALIDATE;
