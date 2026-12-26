//! The snapshot of a project without a diff command (FR-TEC-006, FR-BRD-021): a copy of its
//! files in the Argani home and the unified diff between that copy and the folder of the project.
//! Nothing here writes into the project, follows a symbolic link, or runs a program.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use argani_messages::{Key, key};
use serde::de::DeserializeOwned;
use serde_json::Value;

mod compare;
mod create;
mod manifest;
mod patch;
mod rules;
mod store;
#[cfg(test)]
mod tests;

pub use compare::{diff, verify};
pub use create::create;
pub(crate) use patch::changed_paths;
pub(crate) use store::work_folder_name;
pub use store::{
    Marker, SCHEMA_VERSION, Status, empty_trash, owned_by, publish, remove, snapshot_folder,
};

/// A larger file is recorded with its size and hash, but not copied.
pub const MAXIMUM_FILE_SIZE: u64 = 50_000_000;
/// The most that the copies of one snapshot may take together.
pub const MAXIMUM_SIZE: u64 = 500_000_000;
/// The limit of one comparison (NFR-FAC-005).
pub const DIFF_TIME_LIMIT: Duration = Duration::from_secs(120);

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    /// `size` is the sum of the files that would be copied, `largest` the largest three of them.
    TooLarge {
        size: u64,
        largest: Vec<(String, u64)>,
    },
    /// The file of the snapshot that is missing or damaged.
    Invalid {
        file: PathBuf,
    },
    DiffTimeout,
    /// A file of a newer Argani, which is never taken for a damaged one nor overwritten.
    SchemaNewer {
        file: PathBuf,
        found: u64,
    },
    /// `file` is quoted the way a diff names it when it is a file of the project.
    Io {
        file: String,
        source: io::Error,
    },
}

impl Error {
    /// The catalog entry that reports this error.
    pub fn key(&self) -> Key {
        match self {
            Error::TooLarge { .. } => key::SNAPSHOT_TOO_LARGE,
            Error::Invalid { .. } => key::SNAPSHOT_INVALID,
            Error::DiffTimeout => key::SNAPSHOT_DIFF_TIMEOUT,
            Error::SchemaNewer { .. } => key::HOME_SCHEMA_NEWER,
            Error::Io { .. } => key::IO_ERROR,
        }
    }
}

/// Puts the path on an I/O error, for `map_err`.
fn at(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let file = path.display().to_string();
    move |source| Error::Io { file, source }
}

fn invalid(file: &Path) -> Error {
    Error::Invalid {
        file: file.to_owned(),
    }
}

/// Reads `snapshot.json` or `manifest.json` (PRD-05 section 10.2).
fn parse_versioned<T: DeserializeOwned>(file: &Path, text: Option<Vec<u8>>) -> Result<T> {
    let value = text.and_then(|text| serde_json::from_slice::<Value>(&text).ok());
    let version = value
        .as_ref()
        .and_then(|value| value["schemaVersion"].as_u64());
    match version {
        Some(found) if found > u64::from(SCHEMA_VERSION) => Err(Error::SchemaNewer {
            file: file.to_owned(),
            found,
        }),
        _ => value
            .filter(|_| version == Some(u64::from(SCHEMA_VERSION)))
            .and_then(|value| serde_json::from_value(value).ok())
            .ok_or_else(|| invalid(file)),
    }
}
