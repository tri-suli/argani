use std::fs;
use std::os::unix::fs::PermissionsExt;

use argani_messages::Language;

use super::super::testing::{Fixture, fixture, now};
use crate::actions::framework::Plan;
use crate::actions::{Error, Via};
use crate::board;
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

fn board(task: &Fixture) -> Vec<u8> {
    let board = board::compute(&task.home, now(), Language::En).unwrap();
    serde_json::to_vec(&board).unwrap()
}

fn marked_missing(task: &Fixture, code: &str) -> usize {
    let entries = ledger::read(&task.home).unwrap().entries;
    entries
        .iter()
        .filter(|entry| matches!(entry, Entry::TaskMissing { code: of, .. } if of == code))
        .count()
}

// req: FR-BRD-027 AC 1
#[test]
fn reads_the_same_board_without_the_index_and_rebuilds_it_at_the_next_write() {
    let task = fixture(Folder::built(&[]));
    task.actions().sync(&task.task, None).unwrap();
    let before = board(&task);
    fs::remove_file(task.home.index_file()).unwrap();
    assert_eq!(board(&task), before);
    assert!(!task.home.index_file().exists());
    task.actions().sync(&task.task, None).unwrap();
    assert!(index::read(&task.home).is_some());
}

// req: FR-BRD-027 AC 2, FR-BRD-027 AC 7
#[test]
fn marks_a_deleted_folder_missing_until_a_write_on_it_after_it_is_back() {
    let task = fixture(Folder::spec_approved());
    let other = task.another("Second");
    let actions = task.actions();
    actions.sync(&other, None).unwrap();
    let linking = task.home.project("web").unwrap().paths[0].clone();
    task.put(
        "task.json",
        &serde_json::json!({
            "schemaVersion": 1, "createdAt": "2026-12-01T10:00:00.000Z",
            "workingDirectory": linking, "projectRoot": linking,
            "continues": {"code": "WEB-2", "kind": "fix", "detectedBy": "human", "reason": null},
            "continuesEdited": false, "splitFrom": null, "splitIndex": null,
            "splitReason": null, "after": [], "requestLanguage": null,
        })
        .to_string(),
    );
    let missing = |task: &Fixture| {
        let board = board::compute(&task.home, now(), Language::En).unwrap();
        let found = board.projects.iter().flat_map(|project| &project.tasks);
        let link = found
            .filter(|found| found.code.as_deref() == Some("WEB-1"))
            .find_map(|found| found.continues.as_ref());
        link.unwrap().missing
    };
    let away = task.home.root().join("away");
    fs::rename(&other.folder, &away).unwrap();
    task.another("Third");
    assert_eq!(marked_missing(&task, "WEB-2"), 1);
    assert!(missing(&task));
    fs::rename(&away, &other.folder).unwrap();
    let before = summaries(&task).len();
    actions.sync(&other, None).unwrap();
    let after = summaries(&task);
    assert_eq!(after.len(), before + 1);
    assert_eq!(after.last().unwrap().code, "WEB-2");
    assert!(!missing(&task));
}

// req: FR-BRD-027 AC 6
#[test]
fn brings_the_summary_of_a_stopped_handover_up_to_date_at_the_next_write_on_the_task() {
    // What a stop between `handover.md` and the summary leaves.
    let folder = Folder::clean()
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1));
    let task = fixture(folder);
    task.another("Second");
    let of_first = |task: &Fixture| {
        let found = summaries(task).into_iter();
        found.filter(|summary| summary.code == "WEB-1").count()
    };
    assert_eq!(of_first(&task), 0);
    // A rebuilt index has the task with its folder, so its state is read from the folder.
    fs::remove_file(task.home.index_file()).unwrap();
    task.another("Third");
    let rows = index::read(&task.home).unwrap();
    let row = rows.iter().find(|row| row.code == "WEB-1").unwrap();
    assert!(row.folder.is_some() && row.column.is_none(), "{row:?}");
    let shown = board::compute(&task.home, now(), Language::En).unwrap();
    let mut found = shown.projects.iter().flat_map(|project| &project.tasks);
    assert!(found.any(|found| found.code.as_deref() == Some("WEB-1") && found.column == "Done"));
    task.actions()
        .write_task(&task.task, |_| Ok(Plan::default()))
        .unwrap();
    assert_eq!(of_first(&task), 1);
    assert_eq!(summaries(&task).last().unwrap().column, "Done");
}

#[test]
fn counts_the_ledger_lines_that_the_index_skipped() {
    let task = fixture(Folder::built(&[]));
    fs::write(task.home.ledger_file(), "damaged\n").unwrap();
    let actions = task.actions();
    actions.sync(&task.task, None).unwrap();
    assert_eq!(actions.skipped_lines(), 1);
}

#[test]
fn marks_a_folder_that_is_gone_when_an_action_closes_a_task() {
    let task = fixture(Folder::spec_approved());
    let other = task.another("Second");
    // Only a task that the ledger knows can be marked.
    task.actions().sync(&other, None).unwrap();
    fs::remove_dir_all(other.folder).unwrap();
    task.actions().cancel(&task.task, None, Via::Cli).unwrap();
    assert_eq!(marked_missing(&task, "WEB-2"), 1);
}
