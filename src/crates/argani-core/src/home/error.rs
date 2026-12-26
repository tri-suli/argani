//! Why an operation on the Argani home stopped.

use std::io;
use std::path::{Path, PathBuf};

use argani_messages::{Key, key};
use argani_platform::lock::LockError;

use super::task::TaskCode;
use super::time::Timestamp;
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
        /// The stored file cannot be used at all, as opposed to a value that is refused.
        unreadable: bool,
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
    TaskNotFound {
        task: String,
    },
    TaskExists {
        task: TaskCode,
        slug: String,
    },
    SlugNotDerivable,
    FixesOriginInvalid {
        task: TaskCode,
    },
    TaskDataInvalid {
        task: TaskCode,
        file: PathBuf,
    },
    TaskLinkExists {
        origin: String,
    },
    TaskLinkNotFound,
    /// A report of `intake` that must not become a link.
    TaskLinkRejected {
        origin: String,
    },
    /// The part numbers that wait for each other.
    SplitOrderCycle {
        task: TaskCode,
        cycle: Vec<u32>,
    },
    /// A part number that two parts have, or that `after` names and no part has.
    SplitReportInvalid {
        task: TaskCode,
        index: u32,
    },
    /// Two parts of one report whose descriptions give the same slug.
    SplitSlugShared {
        task: TaskCode,
        slug: String,
        parts: [u32; 2],
    },
    /// Another session holds the claim.
    TaskBusy {
        task: TaskCode,
        claimed_at: Timestamp,
        last_activity: Timestamp,
    },
    /// Another session took the claim of this one over.
    TaskTakenOver {
        task: TaskCode,
        time: Timestamp,
    },
    /// A bug in the caller: a change that needs a claim its session does not hold.
    TaskNotClaimed {
        task: TaskCode,
    },
    /// An agent run was returned as often as allowed and never reported.
    SubagentLimitReached {
        run: u32,
        count: u32,
    },
    LedgerUnwritable {
        file: PathBuf,
        source: io::Error,
    },
    /// A warning: the action is done and the index is filled again later.
    IndexUnwritable {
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
    /// Task folders with the same number or slug.
    TaskFoldersClash(Vec<String>),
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
            Error::TaskNotFound { .. } => Some(key::TASK_NOT_FOUND),
            Error::TaskExists { .. } => Some(key::TASK_EXISTS),
            Error::SlugNotDerivable => Some(key::SLUG_NOT_DERIVABLE),
            Error::FixesOriginInvalid { .. } => Some(key::FIXES_ORIGIN_INVALID),
            Error::TaskDataInvalid { .. } => Some(key::TASK_DATA_INVALID),
            Error::TaskLinkExists { .. } => Some(key::TASK_LINK_EXISTS),
            Error::TaskLinkNotFound => Some(key::TASK_LINK_NOT_FOUND),
            Error::TaskLinkRejected { .. } => Some(key::TASK_LINK_REJECTED),
            Error::SplitOrderCycle { .. } => Some(key::SPLIT_ORDER_CYCLE),
            Error::LedgerUnwritable { .. } => Some(key::LEDGER_UNWRITABLE),
            Error::TaskBusy { .. } => Some(key::TASK_BUSY),
            Error::TaskTakenOver { .. } => Some(key::TASK_TAKEN_OVER),
            Error::SubagentLimitReached { .. } => Some(key::SUBAGENT_LIMIT_REACHED),
            Error::IndexUnwritable { .. } => Some(key::INDEX_UNWRITABLE),
            // The lock layer and the caller report these.
            Error::Lock(_)
            | Error::Io { .. }
            | Error::SplitReportInvalid { .. }
            | Error::SplitSlugShared { .. }
            | Error::TaskNotClaimed { .. } => None,
        }
    }
}

/// The JSON files hold paths as text.
pub(crate) fn utf8(path: &Path) -> Result<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| at(path)(io::ErrorKind::InvalidData.into()))
}

/// What was read, or `None` when the file is missing or damaged. A file of a newer version is
/// neither: it stops the action (PRD-05 section 10.2). For every read whose failure an action
/// would otherwise pass over.
pub fn unless_newer<T>(read: Result<T>) -> Result<Option<T>> {
    match read {
        Ok(found) => Ok(Some(found)),
        Err(newer @ Error::HomeSchemaNewer { .. }) => Err(newer),
        Err(_) => Ok(None),
    }
}

/// Refuses to replace a JSON file of a version after `supported`. One that is missing or
/// damaged may be replaced.
pub fn refuse_newer_file(file: &Path, supported: u64) -> Result<()> {
    let found = std::fs::read(file)
        .ok()
        .and_then(|content| serde_json::from_slice::<serde_json::Value>(&content).ok())
        .and_then(|document| document["schemaVersion"].as_u64())
        .filter(|found| *found > supported);
    match found {
        Some(found) => Err(Error::HomeSchemaNewer {
            file: file.to_owned(),
            found,
        }),
        None => Ok(()),
    }
}

/// Puts the path on an I/O error, for `map_err`.
pub(crate) fn at(path: &Path) -> impl FnOnce(io::Error) -> Error {
    let path = path.to_owned();
    move |source| Error::Io { path, source }
}
