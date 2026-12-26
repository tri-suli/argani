//! `index.db`: a SQLite index of the task folders and the ledger (FR-BRD-027). Nothing in it is
//! a source: it can be deleted at any time and is filled again from both.

#[cfg(test)]
mod tests;

use std::collections::BTreeSet;
use std::io;

use argani_platform::lock::LockGuard;
use rusqlite::config::DbConfig;
use rusqlite::{Connection, ErrorCode, TransactionBehavior};
use serde::Serialize;
use serde_json::json;

use crate::home::{ArganiHome, Error, LinkKind, Result, TaskCode, TaskData, request_title};
use crate::ledger;

/// Another number means other tables; such a database is emptied and filled again.
const INDEX_SCHEMA_VERSION: i64 = 1;

/// A task whose folder exists has `folder`; one whose folder is gone has the fields of its last
/// summary. No column or stage of an existing task is kept, so the folder stays its only source.
const TABLE: &str = "DROP TABLE IF EXISTS task;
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

type Failure = Box<dyn std::error::Error>;

const INSERT: &str = "INSERT INTO task
SELECT value ->> 'code', value ->> 'project', value ->> 'folder', value ->> 'title',
    value ->> 'continuesCode', value ->> 'continuesKind', value ->> 'column',
    value ->> 'createdAt', value ->> 'doneAt', value ->> 'cancelled'
FROM json_each(?1)";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Row {
    code: String,
    project: String,
    /// The name of the folder in `tasks/`.
    folder: Option<String>,
    title: String,
    continues_code: Option<String>,
    continues_kind: Option<LinkKind>,
    column: Option<String>,
    created_at: Option<String>,
    done_at: Option<String>,
    cancelled: Option<bool>,
}

/// The rows of the index, read from the folders and the ledger, and the damaged ledger lines.
fn rows(home: &ArganiHome) -> Result<(Vec<Row>, usize)> {
    let ledger = ledger::read(home)?;
    let tasks = ledger.tasks();
    let registered = home.projects()?;
    let names: BTreeSet<&str> = registered
        .iter()
        .map(|file| file.folder.as_str())
        .chain(tasks.keys().map(|(project, _)| *project))
        .collect();
    let mut rows = Vec::new();
    let mut present = BTreeSet::new();
    for name in names {
        let prefix = registered
            .iter()
            .find(|file| file.folder == name)
            .and_then(|file| file.project.as_ref().ok())
            .map(|project| &project.prefix);
        for folder in home.task_folders(name)? {
            let Some(number) = folder.number else {
                continue;
            };
            present.insert((name, number));
            // Without a readable project file there is no code.
            let Some(prefix) = prefix.cloned() else {
                continue;
            };
            let code = TaskCode { prefix, number };
            let link = TaskData::read(&folder.path, &code)
                .ok()
                .and_then(|data| data.continues);
            rows.push(Row {
                code: code.to_string(),
                project: name.to_owned(),
                title: request_title(&folder.path),
                folder: Some(folder.name),
                continues_code: link.as_ref().map(|link| link.code.clone()),
                continues_kind: link.map(|link| link.kind),
                column: None,
                created_at: None,
                done_at: None,
                cancelled: None,
            });
        }
    }
    for ((project, code), state) in &tasks {
        let gone = TaskCode::parse(code).is_some_and(|c| !present.contains(&(*project, c.number)));
        if let Some(summary) = state.summary.filter(|_| gone) {
            let link = summary.continues.as_ref();
            rows.push(Row {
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
    Ok((rows, ledger.skipped_lines))
}

fn replace(database: &Connection, rows: &str) -> rusqlite::Result<()> {
    database
        .execute_batch(TABLE)
        .and_then(|()| database.execute(INSERT, [rows]))
        .and_then(|_| database.pragma_update(None, "user_version", INDEX_SCHEMA_VERSION))
}

/// Fills the database in one transaction and returns the damaged ledger lines. The sources are
/// read after the write lock of the database is taken, so that a slower writer never puts older
/// data over newer.
// shortcut: every write action reads every task folder; update single rows when that shows in
// the time of an action.
fn fill(database: &mut Connection, home: &ArganiHome) -> std::result::Result<usize, Failure> {
    let transaction = database.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let version = transaction.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0));
    if !matches!(version, Ok(0 | INDEX_SCHEMA_VERSION)) {
        return Err("the index has another schema".into());
    }
    let (rows, skipped_lines) = rows(home).map_err(|error| format!("{error:?}"))?;
    replace(&transaction, &json!(rows).to_string()).and_then(|()| transaction.commit())?;
    Ok(skipped_lines)
}

/// Another writer kept the database longer than SQLite waits (5 s).
fn is_busy(failure: &Failure) -> bool {
    let error = failure.downcast_ref::<rusqlite::Error>();
    error.and_then(rusqlite::Error::sqlite_error_code) == Some(ErrorCode::DatabaseBusy)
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

/// Brings the index up to date and returns the damaged ledger lines (`data-line-skipped`). The
/// guard is the lock of the write action; writers that hold different locks wait for each other
/// in SQLite. A failure never undoes the action: report it as the warning `index-unwritable`,
/// and a later action fills the index again.
pub fn refresh(home: &ArganiHome, _action_lock: &LockGuard<'_>) -> Result<usize> {
    let file = home.index_file();
    let outcome = Connection::open(&file)
        .map_err(Failure::from)
        .and_then(|mut database| {
            fill(&mut database, home).or_else(|failure| {
                if is_busy(&failure) {
                    return Err(failure);
                }
                empty(&database)?;
                fill(&mut database, home)
            })
        });
    outcome.map_err(|source| Error::IndexUnwritable {
        source: io::Error::other(source.to_string()),
        file,
    })
}
