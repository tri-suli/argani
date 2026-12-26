//! Why an operation on the Argani home stopped.

use std::io;
use std::path::{Path, PathBuf};

use argani_messages::{Key, key};

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug)]
pub enum Error {
    /// `$ARGANI_HOME` is not absolute or holds `..`.
    ArganiHomeInvalid {
        value: String,
    },
    ArganiHomeNotDirectory {
        home: PathBuf,
    },
    /// `problem` is the catalog label that fills `{problem}`.
    HomeFileInvalid {
        home: PathBuf,
        problem: Key,
    },
    HomeSchemaNewer {
        file: PathBuf,
        found: u64,
    },
    HomeLegacyData {
        home: PathBuf,
    },
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

impl Error {
    /// The catalog entry that reports this error, when there is one.
    pub fn key(&self) -> Option<Key> {
        match self {
            Error::ArganiHomeInvalid { .. } => Some(key::ARGANI_HOME_INVALID),
            Error::ArganiHomeNotDirectory { .. } => Some(key::ARGANI_HOME_NOT_DIRECTORY),
            Error::HomeFileInvalid { .. } => Some(key::HOME_FILE_INVALID),
            Error::HomeSchemaNewer { .. } => Some(key::HOME_SCHEMA_NEWER),
            Error::HomeLegacyData { .. } => Some(key::HOME_LEGACY_DATA),
            Error::Io { .. } => None,
        }
    }
}

/// Puts the path on an I/O error, for `map_err`.
pub(super) fn at(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::Io { path, source }
}
