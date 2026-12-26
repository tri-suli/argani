//! `index.db`: a SQLite index of the task folders and the ledger (FR-BRD-027). Nothing in it is
//! a source: it can be deleted at any time and is filled again from both.

#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::time::Duration;

use argani_platform::lock::{Lock, LockGuard};
use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, OpenFlags, TransactionBehavior};
use serde::{Deserialize, Serialize};

use crate::home::{
    ArganiHome, Error, LinkKind, Result, TaskCode, TaskData, TaskFolder, request_title,
};
use crate::ledger;

/// Another number means other tables; such a database is emptied and filled again.
const INDEX_SCHEMA_VERSION: i64 = 1;
/// How long SQLite waits for another writer.
const BUSY_TIMEOUT: Duration = Duration::from_secs(1);

/// A task whose folder exists has `folder`; one whose folder is gone has the fields of its last
/// summary. No column or stage of an existing task is kept, so the folder stays its only source.
const TABLES: &str = "DROP TABLE IF EXISTS source;
CREATE TABLE source (ledger_bytes INTEGER NOT NULL, folders TEXT NOT NULL);
DROP TABLE IF EXISTS task;
CREATE TABLE task (
    code TEXT NOT NULL,
    project TEXT NOT NULL,
    folder TEXT,
    title TEXT NOT NULL,
    continues_code TEXT,
    continues_kind TEXT,
    board_column TEXT,
    created_at TEXT,
    done_at TEXT,
    cancelled INTEGER
)";

struct Failure {
    /// Whether emptying the database can help: SQLite cannot use it, or it has another schema.
    /// Another writer that keeps it too long is no damage, and neither is an unreadable source.
    damage: bool,
    message: String,
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        Failure {
            damage: error.sqlite_error_code() != Some(ErrorCode::DatabaseBusy),
            message: error.to_string(),
        }
    }
}

const INSERT: &str = "INSERT INTO task
SELECT value ->> 'code', value ->> 'project', value ->> 'folder', value ->> 'title',
    value ->> 'continuesCode', value ->> 'continuesKind', value ->> 'column',
    value ->> 'createdAt', value ->> 'doneAt', value ->> 'cancelled'
FROM json_each(?1)";

/// One task of the index. `column`, `created_at`, `done_at`, and `cancelled` are set only for
/// a task whose folder is gone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexedTask {
    pub code: String,
    pub project: String,
    /// The name of the folder in `tasks/`.
    pub folder: Option<String>,
    pub title: String,
    pub continues_code: Option<String>,
    pub continues_kind: Option<LinkKind>,
    pub column: Option<String>,
    pub created_at: Option<String>,
    pub done_at: Option<String>,
    pub cancelled: Option<bool>,
}

/// Of each project: its prefix, `None` when its file cannot be read or is not there, and the
/// names of its task folders.
type Folders = BTreeMap<String, (Option<String>, Vec<String>)>;

fn names_of(folders: &[TaskFolder]) -> Vec<String> {
    folders.iter().map(|folder| folder.name.clone()).collect()
}

/// The rows of the index, with the task folders and the length and the damaged lines of the
/// ledger that they were read with.
fn rows(home: &ArganiHome) -> Result<(Vec<IndexedTask>, Folders, u64, usize)> {
    let ledger = ledger::read(home)?;
    let tasks = ledger.tasks();
    let registered = home.projects()?;
    let names: BTreeSet<&str> = registered
        .iter()
        .map(|file| file.folder.as_str())
        .chain(tasks.keys().map(|(project, _)| *project))
        .collect();
    let mut rows = Vec::new();
    // By project: its prefix when its file is readable, and its task folders.
    let mut projects = BTreeMap::new();
    for name in names {
        let prefix = registered
            .iter()
            .find(|file| file.folder == name)
            .and_then(|file| file.project.as_ref().ok())
            .map(|project| &project.prefix);
        let folders = home.task_folders(name)?;
        for folder in &folders {
            // Without a number or a readable project file there is no code.
            let (Some(number), Some(prefix)) = (folder.number, prefix) else {
                continue;
            };
            let code = TaskCode {
                prefix: prefix.clone(),
                number,
            };
            let link = TaskData::read(&folder.path, &code)
                .ok()
                .and_then(|data| data.continues);
            rows.push(IndexedTask {
                code: code.to_string(),
                project: name.to_owned(),
                title: request_title(&folder.path),
                folder: Some(folder.name.clone()),
                continues_code: link.as_ref().map(|link| link.code.clone()),
                continues_kind: link.map(|link| link.kind),
                column: None,
                created_at: None,
                done_at: None,
                cancelled: None,
            });
        }
        projects.insert(name, (prefix.map(String::as_str), folders));
    }
    for ((project, code), state) in &tasks {
        let gone = TaskCode::parse(code).is_some_and(|task| {
            projects
                .get(project)
                .is_none_or(|(prefix, folders)| !ledger::has_folder(folders, *prefix, &task))
        });
        if let Some(summary) = state.summary.filter(|_| gone) {
            let link = summary.continues.as_ref();
            rows.push(IndexedTask {
                code: summary.code.clone(),
                project: summary.project.clone(),
                folder: None,
                title: summary.title.clone(),
                continues_code: link.map(|link| link.code.clone()),
                continues_kind: link.map(|link| link.kind),
                column: Some(summary.column.clone()),
                created_at: Some(summary.created_at.clone()),
                done_at: summary.done_at.clone(),
                cancelled: Some(summary.cancelled),
            });
        }
    }
    let folders = projects
        .into_iter()
        .map(|(name, (prefix, folders))| {
            let prefix = prefix.map(str::to_owned);
            (name.to_owned(), (prefix, names_of(&folders)))
        })
        .collect();
    Ok((rows, folders, ledger.bytes, ledger.skipped_lines))
}

fn replace(
    database: &Connection,
    rows: &str,
    folders: &str,
    ledger_bytes: u64,
) -> rusqlite::Result<()> {
    database
        .execute_batch(TABLES)
        .and_then(|()| {
            // A file length always fits.
            let bytes = i64::try_from(ledger_bytes).unwrap_or(i64::MAX);
            database.execute("INSERT INTO source VALUES (?1, ?2)", (bytes, folders))
        })
        .and_then(|_| database.execute(INSERT, [rows]))
        .and_then(|_| database.pragma_update(None, "user_version", INDEX_SCHEMA_VERSION))
}

/// Fills the database in one transaction and returns the damaged ledger lines. The sources are
/// read after the write lock of the database is taken, so that a slower writer never puts older
/// data over newer.
// shortcut: every write action reads every task folder, about 70 ms of CPU for 500 tasks and
// 270 ms for 2000, against 200 ms per step (NFR-FAC-001); update single rows before projects
// reach that size.
fn fill(database: &mut Connection, home: &ArganiHome) -> std::result::Result<usize, Failure> {
    let (transaction, version) = database
        .transaction_with_behavior(TransactionBehavior::Immediate)
        .and_then(|transaction| {
            transaction
                .query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))
                .map(|version| (transaction, version))
        })?;
    if ![0, INDEX_SCHEMA_VERSION].contains(&version) {
        return Err(Failure {
            damage: true,
            message: "the index has another schema".to_owned(),
        });
    }
    let (rows, folders, ledger_bytes, skipped_lines) = rows(home).map_err(|error| Failure {
        damage: false,
        message: format!("{error:?}"),
    })?;
    // Rows of strings and flags always serialize; SQLite would reject an empty text anyway.
    let rows = serde_json::to_string(&rows).unwrap_or_default();
    let folders = serde_json::to_string(&folders).unwrap_or_default();
    replace(&transaction, &rows, &folders, ledger_bytes).and_then(|()| transaction.commit())?;
    Ok(skipped_lines)
}

/// Empties a database that is damaged or has another schema. SQLite does this under its own
/// locks, so no other process is left with a removed file.
fn empty(database: &Connection) -> rusqlite::Result<()> {
    let reset = DbConfig::SQLITE_DBCONFIG_RESET_DATABASE;
    database
        .set_db_config(reset, true)
        .and_then(|_| database.execute_batch("VACUUM"))
        .and_then(|()| database.set_db_config(reset, false))
        .map(drop)
}

/// Opens the index of `home` without following a link at the file or above it: a link there
/// would make SQLite change a file outside the home. The home itself may be a link.
fn open(home: &ArganiHome, mode: OpenFlags) -> rusqlite::Result<Connection> {
    let flags = mode | OpenFlags::SQLITE_OPEN_NOFOLLOW | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    Connection::open_with_flags(home.real_index_file(), flags)
        .and_then(|database| database.busy_timeout(BUSY_TIMEOUT).map(|()| database))
}

fn update(home: &ArganiHome) -> std::result::Result<usize, Failure> {
    let mode = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_CREATE;
    let mut database = open(home, mode)?;
    // The database can always be built again, so it is not worth a wait for the disk. A file
    // that SQLite cannot use is reported and repaired by `fill`.
    let _ = database.pragma_update(None, "synchronous", "OFF");
    fill(&mut database, home).or_else(|failure| {
        if !failure.damage {
            return Err(failure);
        }
        empty(&database)?;
        fill(&mut database, home)
    })
}

/// Brings the index up to date and returns the damaged ledger lines (`data-line-skipped`). The
/// guard is the lock of the write action; writers that hold different locks wait for each other
/// in SQLite. A failure never undoes the action: report it as the warning `index-unwritable`,
/// and a later action fills the index again.
pub fn refresh(home: &ArganiHome, action_lock: &LockGuard<'_>) -> Result<usize> {
    debug_assert!(
        matches!(action_lock.lock(), Lock::Task { .. } | Lock::Project { .. }),
        "the lock of a write action is needed"
    );
    update(home).map_err(|failure| Error::IndexUnwritable {
        source: io::Error::other(failure.message),
        file: home.index_file(),
    })
}

/// The tasks as one JSON value with the task folders, only from an index of this schema and of
/// a ledger of this length. One statement, so that all of it is from one moment.
const CURRENT_TASKS: &str = "SELECT (
    SELECT json_group_array(json_object('code', code, 'project', project, 'folder', folder,
        'title', title, 'continuesCode', continues_code, 'continuesKind', continues_kind,
        'column', board_column, 'createdAt', created_at, 'doneAt', done_at,
        'cancelled', json(CASE cancelled WHEN 1 THEN 'true' WHEN 0 THEN 'false' ELSE 'null' END)))
    FROM (SELECT * FROM task ORDER BY project, code)), folders
FROM pragma_user_version, source
WHERE user_version = ?1 AND ledger_bytes = ?2";

/// Whether every project has the prefix and the task folders that the index was filled from.
fn is_as_filled(home: &ArganiHome, stored: &Folders) -> Option<bool> {
    let registered = home.projects().ok()?;
    let names: BTreeSet<&str> = registered
        .iter()
        .map(|file| file.folder.as_str())
        .chain(stored.keys().map(String::as_str))
        .collect();
    for name in names {
        let prefix = registered
            .iter()
            .find(|file| file.folder == name)
            .and_then(|file| file.project.as_ref().ok())
            .map(|project| project.prefix.clone());
        let found = (prefix, names_of(&home.task_folders(name).ok()?));
        // A project without task folders that the index does not know adds no row.
        if stored
            .get(name)
            .map_or(!found.1.is_empty(), |kept| *kept != found)
        {
            return Some(false);
        }
    }
    Some(true)
}

/// The tasks of the index, or `None` when it is not current: missing, damaged, of another
/// schema, older than the ledger, or filled from other prefixes or task folders than there are.
/// The caller then reads the folders and the ledger itself. Takes no lock and writes nothing.
/// Limit: a title or a `continues` link that was changed by hand in the files of a task does not
/// show here until the next write action.
pub fn read(home: &ArganiHome) -> Option<Vec<IndexedTask>> {
    let ledger_bytes = fs::metadata(home.ledger_file()).map_or(0, |found| found.len());
    // No ledger is longer than an i64 counts.
    let current = [
        INDEX_SCHEMA_VERSION,
        i64::try_from(ledger_bytes).unwrap_or(-1),
    ];
    let (tasks, folders): (String, String) = open(home, OpenFlags::SQLITE_OPEN_READ_ONLY)
        .and_then(|database| {
            database.query_row(CURRENT_TASKS, current, |row| {
                row.get(0).and_then(|tasks| Ok((tasks, row.get(1)?)))
            })
        })
        .ok()?;
    let folders = serde_json::from_str(&folders).ok()?;
    is_as_filled(home, &folders)?.then_some(())?;
    serde_json::from_str(&tasks).ok()
}
