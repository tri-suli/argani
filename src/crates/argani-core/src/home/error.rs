//! Why an operation on the Argani home stopped.

use std::io;
use std::path::{Path, PathBuf};

use argani_messages::{Key, key};
use argani_platform::lock::LockError;

use super::violation::Violation;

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
    /// A `project.json`, or the values meant for one, that cannot be accepted.
    ConfigInvalid {
        project: String,
        file: PathBuf,
        violations: Vec<Violation>,
    },
    RegistryInconsistent {
        home: PathBuf,
        problem: RegistryProblem,
    },
    /// `unreadable` lists the project files that could not take part in the search.
    ProjectNotRegistered {
        directory: PathBuf,
        unreadable: Vec<PathBuf>,
    },
    LedgerUnwritable {
        file: PathBuf,
        source: io::Error,
    },
    Lock(LockError),
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

/// What is wrong in the registry. The catalog has no text for `{problem}` yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RegistryProblem {
    ProjectsShareDirectory(Vec<String>),
    ProjectsSharePrefix(Vec<String>),
    /// A project folder with tasks but without `project.json`.
    ProjectWithoutFile(String),
}

impl From<LockError> for Error {
    fn from(error: LockError) -> Self {
        Error::Lock(error)
    }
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
            Error::ConfigInvalid { .. } => Some(key::PROJECT_CONFIG_INVALID),
            Error::RegistryInconsistent { .. } => Some(key::REGISTRY_INCONSISTENT),
            Error::ProjectNotRegistered { .. } => Some(key::PROJECT_NOT_REGISTERED),
            Error::LedgerUnwritable { .. } => Some(key::LEDGER_UNWRITABLE),
            // The lock layer and the caller report these.
            Error::Lock(_) | Error::Io { .. } => None,
        }
    }
}

/// Puts the path on an I/O error, for `map_err`.
pub(super) fn at(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::Io { path, source }
}
