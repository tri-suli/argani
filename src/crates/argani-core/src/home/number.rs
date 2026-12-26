//! The task numbers that `ledger.jsonl` remembers, so that a number is never used twice
//! (FR-BRD-007). The other entries of the ledger are not read here.

use std::fs;
use std::io;

use serde_json::Value;

use super::ArganiHome;
use super::error::{Result, at};

const TASK_NUMBER: &str = "task-number";

pub(super) struct TaskNumber {
    pub prefix: String,
    pub project: String,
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
            (Some(prefix), Some(project), Some(_)) => numbers.push(TaskNumber { prefix, project }),
            _ => skipped += 1,
        }
    }
    Ok((numbers, skipped))
}
