//! The task numbers that `ledger.jsonl` remembers, so that a number is never used twice
//! (FR-BRD-007). The other entries of the ledger are not read here.

use std::fs;
use std::io;

use argani_platform::file;
use serde_json::{Value, json};

use super::ArganiHome;
use super::error::{Error, Result, at};

const TASK_NUMBER: &str = "task-number";
const LEDGER_SCHEMA_VERSION: u64 = 1;

pub(super) struct TaskNumber {
    pub prefix: String,
    pub project: String,
    pub number: u64,
}

/// Every `task-number` entry, and how many damaged lines were skipped.
pub(super) fn task_numbers(home: &ArganiHome) -> Result<(Vec<TaskNumber>, usize)> {
    let path = home.ledger_file();
    let content = match fs::read(&path) {
        Ok(content) => content,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(at(&path)(error)),
    };
    let mut numbers = Vec::new();
    let mut skipped = 0;
    for line in content
        .split(|byte| *byte == b'\n')
        .filter(|line| !line.is_empty())
    {
        let Ok(Value::Object(entry)) = serde_json::from_slice(line) else {
            skipped += 1;
            continue;
        };
        if entry.get("kind").and_then(Value::as_str) != Some(TASK_NUMBER) {
            continue;
        }
        let text = |key| entry.get(key).and_then(Value::as_str).map(str::to_owned);
        match (
            text("prefix"),
            text("project"),
            entry.get("number").and_then(Value::as_u64),
        ) {
            (Some(prefix), Some(project), Some(number)) => numbers.push(TaskNumber {
                prefix,
                project,
                number,
            }),
            _ => skipped += 1,
        }
    }
    Ok((numbers, skipped))
}

/// Adds the entry durably; it is written before the task folder exists.
pub(super) fn record_number(
    home: &ArganiHome,
    time: &str,
    prefix: &str,
    project: &str,
    number: u64,
) -> Result<()> {
    let path = home.ledger_file();
    let line = json!({
        "ts": time,
        "schemaVersion": LEDGER_SCHEMA_VERSION,
        "kind": TASK_NUMBER,
        "prefix": prefix,
        "project": project,
        "number": number,
    });
    file::append_line(&path, &line.to_string(), true)
        .map_err(|source| Error::LedgerUnwritable { file: path, source })
}
