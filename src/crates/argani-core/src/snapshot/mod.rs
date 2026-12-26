//! The snapshot of a project without a diff command (FR-TEC-006, FR-BRD-021): a copy of its
//! files in the Argani home and the unified diff between that copy and the folder of the project.
//! Nothing here writes into the project, follows a symbolic link, or runs a program.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use argani_messages::{Key, key};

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
pub use store::{Marker, SCHEMA_VERSION, Status, empty_trash, publish, remove, snapshot_folder};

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
