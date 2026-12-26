use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::super::testing::{Fixture, fixture};
use crate::actions::framework::Plan;
use crate::actions::{Error, Via};
use crate::home;
use crate::index;
use crate::ledger::{self, Entry, TaskSummary};
use crate::stage::tests::{Folder, decision, handover};

fn summaries(task: &Fixture) -> Vec<TaskSummary> {
    let entries = ledger::read(&task.home).unwrap().entries;
    entries
        .into_iter()
        .filter_map(|entry| match entry {
            Entry::TaskSummary(summary) => Some(summary),
            _ => None,
        })
        .collect()
}

fn mode(path: std::path::PathBuf, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

// req: FR-ARC-004 AC 4
#[test]
fn writes_nothing_when_the_ledger_cannot_be_added_to() {
    let task = fixture(Folder::spec_approved());
    let file = task.home.ledger_file();
    fs::write(&file, "").unwrap();
    mode(file.clone(), 0o400);
    let before = task.tree();
    let result = task.actions().cancel(&task.task, None, Via::Cli);
    assert!(
        matches!(
            result,
            Err(Error::Home(home::Error::LedgerUnwritable { .. }))
        ),
        "{result:?}"
    );
    assert_eq!(task.tree(), before);
}

#[test]
fn records_the_summary_once_and_fills_a_missing_index() {
    let task = fixture(Folder::built(&[]));
    let actions = task.actions();
    actions.sync(&task.task, None).unwrap();
    actions.sync(&task.task, None).unwrap();
    let found = summaries(&task);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].column, "Review");
    assert_eq!(found[0].code, "WEB-1");
    assert!(!found[0].cancelled);
    assert!(actions.take_warnings().is_empty());

    fs::remove_file(task.home.index_file()).unwrap();
    actions.sync(&task.task, None).unwrap();
    assert!(index::read(&task.home).is_some());
    actions.cancel(&task.task, None, Via::Cli).unwrap();
    assert!(summaries(&task).pop().unwrap().cancelled);
}

#[test]
fn records_when_the_task_was_done() {
    let folder = Folder::clean()
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1));
    let task = fixture(folder);
    // Any write action of a Done task brings its summary up to date.
    task.actions()
        .write_task(&task.task, |_| Ok(Plan::default()))
        .unwrap();
    let summary = summaries(&task).pop().unwrap();
    assert_eq!(summary.column, "Done");
    assert_eq!(summary.done_at.as_deref(), Some("2026-12-05T10:00:00.000Z"));
}

#[test]
fn only_warns_when_the_index_cannot_be_written() {
    let task = fixture(Folder::spec_approved());
    fs::create_dir_all(task.home.index_file()).unwrap();
    let actions = task.actions();
    actions.cancel(&task.task, None, Via::Cli).unwrap();
    let warnings = actions.take_warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(matches!(warnings[0], home::Error::IndexUnwritable { .. }));
    assert!(task.has("cancel.md"));
}
