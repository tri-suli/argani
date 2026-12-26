use std::fs;

use argani_messages::Language;

use super::super::testing::{Fixture, finishes_in_child, fixture, in_child, now, refusal};
use super::*;
use crate::actions::{Error, Refusal};
use crate::board;
use crate::home::{self, FoundTask, SplitAfter, SplitReason, TaskData};
use crate::stage::tests::Folder;

fn origin() -> Fixture {
    let task = fixture(Folder::spec_approved());
    let root = task.home.project("web").unwrap().paths[0].clone();
    let data = serde_json::json!({
        "schemaVersion": 1, "createdAt": "2026-12-01T10:00:00.000Z",
        "workingDirectory": root, "projectRoot": root, "continues": null,
        "continuesEdited": false, "splitFrom": null, "splitIndex": null,
        "splitReason": null, "after": [], "requestLanguage": null,
    });
    task.put("task.json", &data.to_string());
    task
}

fn part(index: u32, description: &str, after: &[u32]) -> SplitPart {
    SplitPart {
        index,
        description: description.to_owned(),
        reason: SplitReason::IndependentAreas,
        after: after.iter().copied().map(SplitAfter::Part).collect(),
    }
}

fn report(parts: Vec<SplitPart>) -> SplitReport {
    SplitReport {
        parts,
        ..SplitReport::default()
    }
}

fn codes(created: &SplitTasks) -> Vec<String> {
    let tasks = created.tasks.iter();
    tasks.map(|task| task.code.to_string()).collect()
}

#[test]
fn records_the_report_and_creates_the_parts_from_the_first_one() {
    let task = origin();
    let actions = task.actions();
    let first = report(vec![part(2, "Export", &[]), part(3, "Import", &[2])]);
    let created = actions.split_task(&task.task, None, &first).unwrap();
    assert_eq!(codes(&created), ["WEB-2", "WEB-3"]);
    // A second run takes the recorded parts, not the new report.
    fs::remove_dir_all(&created.tasks[1].folder).unwrap();
    let other = report(vec![part(2, "Something else", &[])]);
    let again = actions.split_task(&task.task, None, &other).unwrap();
    assert_eq!(again.tasks.len(), 1);
    assert_eq!(again.tasks[0].title, "Import");
}

#[test]
fn writes_nothing_for_parts_that_wait_for_each_other() {
    let task = origin();
    let before = task.tree();
    let circle = report(vec![part(2, "Export", &[3]), part(3, "Import", &[2])]);
    let result = task.actions().split_task(&task.task, None, &circle);
    assert!(
        matches!(
            result,
            Err(Error::Home(home::Error::SplitOrderCycle { .. }))
        ),
        "{result:?}"
    );
    assert_eq!(task.tree(), before);
}

#[test]
fn records_that_the_work_cannot_be_split_and_still_takes_a_later_report() {
    let task = origin();
    let actions = task.actions();
    let cannot = SplitReport {
        cannot_split: Some("one change".to_owned()),
        criteria_count: Some(12),
        ..SplitReport::default()
    };
    let created = actions.split_task(&task.task, None, &cannot).unwrap();
    assert!(created.tasks.is_empty());
    let parts = report(vec![part(2, "Export", &[])]);
    let created = actions.split_task(&task.task, None, &parts).unwrap();
    assert_eq!(codes(&created), ["WEB-2"]);
}

#[test]
fn splits_no_closed_task() {
    let task = origin();
    task.put("cancel.md", "x\n");
    let parts = report(vec![part(2, "Export", &[])]);
    let result = task.actions().split_task(&task.task, None, &parts);
    assert!(matches!(refusal(result), Refusal::TaskClosed { .. }));
    assert_eq!(task.home.task_folders("web").unwrap().len(), 1);
}

#[test]
fn refuses_a_session_that_another_one_holds_the_task_against() {
    let task = origin();
    task.claim(&"b".repeat(32));
    let session = SessionId::parse(&"a".repeat(32)).unwrap();
    let parts = report(vec![part(2, "Export", &[])]);
    let result = task
        .actions()
        .split_task(&task.task, Some(&session), &parts);
    assert!(
        matches!(result, Err(Error::Home(home::Error::TaskBusy { .. }))),
        "{result:?}"
    );
}

#[test]
fn stops_at_a_part_whose_name_a_cancelled_task_has() {
    let task = origin();
    let cancelled = task.home.tasks_folder("web").join("02-export");
    fs::create_dir_all(&cancelled).unwrap();
    fs::write(cancelled.join("cancel.md"), "x\n").unwrap();
    let parts = report(vec![part(2, "Export", &[])]);
    let result = task.actions().split_task(&task.task, None, &parts);
    assert!(
        matches!(result, Err(Error::Home(home::Error::TaskExists { .. }))),
        "{result:?}"
    );
}

/// The title, `splitFrom`, `splitIndex`, and `after` of a task.
fn part_of(task: &FoundTask) -> (String, Option<String>, Option<u32>, Vec<String>) {
    let data = TaskData::read(&task.folder, &task.code).unwrap();
    (
        task.title.clone(),
        data.split_from,
        data.split_index,
        data.after,
    )
}

// req: FR-BRD-011 AC 1
#[test]
fn links_the_parts_to_the_origin_and_in_their_order() {
    let task = origin();
    let parts = report(vec![part(2, "Export", &[]), part(3, "Import", &[2])]);
    let created = task.actions().split_task(&task.task, None, &parts).unwrap();
    let found: Vec<_> = created.tasks.iter().map(part_of).collect();
    let from = Some("WEB-1".to_owned());
    assert_eq!(
        found,
        [
            ("Export".to_owned(), from.clone(), Some(2), Vec::new()),
            ("Import".to_owned(), from, Some(3), vec!["WEB-2".to_owned()]),
        ]
    );
    let board = board::compute(&task.home, now(), Language::En).unwrap();
    let mut tasks = board.projects.iter().flat_map(|project| &project.tasks);
    let shown = tasks.find(|found| found.code.as_deref() == Some("WEB-1"));
    assert_eq!(shown.unwrap().split_into, ["WEB-2", "WEB-3"]);
}

/// In a child of the test below: the split that the crash interface stops.
#[test]
fn splits_in_a_child_process() {
    in_child(|actions, task| {
        let first = report(vec![part(2, "Export", &[]), part(3, "Import", &[2])]);
        actions.split_task(task, None, &first).unwrap();
    });
}

// req: FR-BRD-011 AC 2
#[test]
fn creates_only_the_missing_part_of_the_first_report_after_a_stop() {
    let child = "actions::split::tests::splits_in_a_child_process";
    let mut stopped_between = false;
    for operation in 1.. {
        let task = origin();
        if finishes_in_child(&task, child, operation) {
            break;
        }
        if task.home.task_folders("web").unwrap().len() != 2 {
            continue;
        }
        stopped_between = true;
        let other = report(vec![part(2, "Something else", &[])]);
        let created = task.actions().split_task(&task.task, None, &other).unwrap();
        assert_eq!(codes(&created), ["WEB-3"], "after {operation}");
        assert_eq!(created.tasks[0].title, "Import");
        break;
    }
    assert!(stopped_between);
}

// req: FR-BRD-011 AC 6
#[test]
fn goes_on_after_a_damaged_split_entry() {
    let task = origin();
    let actions = task.actions();
    let first = report(vec![part(2, "Export", &[])]);
    actions.split_task(&task.task, None, &first).unwrap();
    let file = task.task.folder.join("history.jsonl");
    let history = fs::read_to_string(&file).unwrap();
    let damaged: String = history
        .lines()
        .map(|line| match line.contains("\"split\"") {
            true => "damaged\n".to_owned(),
            false => format!("{line}\n"),
        })
        .collect();
    assert_ne!(damaged, history);
    fs::write(file, damaged).unwrap();
    let again = report(vec![part(2, "Export", &[]), part(3, "Import", &[])]);
    let created = actions.split_task(&task.task, None, &again).unwrap();
    assert_eq!(created.skipped_lines, 1);
    let found: Vec<_> = created.tasks.iter().map(part_of).collect();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].0.as_str(), found[0].2), ("Import", Some(3)));
}

#[test]
fn takes_a_new_report_after_a_revision() {
    let task = origin();
    let actions = task.actions();
    let first = report(vec![part(2, "Export", &[])]);
    actions.split_task(&task.task, None, &first).unwrap();
    task.put("revisions/1/revise-note.md", "x\n");
    let next = report(vec![part(2, "Import", &[])]);
    let created = actions.split_task(&task.task, None, &next).unwrap();
    assert_eq!(codes(&created), ["WEB-3"]);
}

#[test]
fn warns_when_the_index_cannot_follow_the_parts() {
    let task = origin();
    fs::create_dir_all(task.home.index_file()).unwrap();
    let actions = task.actions();
    let parts = report(vec![part(2, "Export", &[])]);
    actions.split_task(&task.task, None, &parts).unwrap();
    // One for the write on the origin, one for the part.
    assert_eq!(actions.take_warnings().len(), 2);
}

/// How many summaries the ledger has of each task.
fn summaries(task: &Fixture) -> Vec<(String, usize)> {
    let entries = crate::ledger::read(&task.home).unwrap().entries;
    let mut found = std::collections::BTreeMap::new();
    for entry in entries {
        if let crate::ledger::Entry::TaskSummary(summary) = entry {
            *found.entry(summary.code).or_insert(0) += 1;
        }
    }
    found.into_iter().collect()
}

#[test]
fn leaves_no_part_without_a_summary_after_a_stop_at_any_file_operation() {
    let child = "actions::split::tests::splits_in_a_child_process";
    let mut stopped = 0;
    for operation in 1.. {
        let task = origin();
        if finishes_in_child(&task, child, operation) {
            break;
        }
        stopped += 1;
        let report = report(vec![part(2, "Export", &[]), part(3, "Import", &[2])]);
        let actions = task.actions();
        actions.split_task(&task.task, None, &report).unwrap();
        // A stop can cost a number, so the codes are those of the folders.
        let parts = |found: Vec<(String, usize)>| {
            let found = found.into_iter().filter(|(code, _)| code != "WEB-1");
            found.collect::<Vec<_>>()
        };
        let folders = task.home.task_folders("web").unwrap();
        let numbers = folders.iter().filter_map(|folder| folder.number);
        let mut once: Vec<_> = numbers
            .filter(|number| *number > 1)
            .map(|number| (format!("WEB-{number}"), 1))
            .collect();
        once.sort();
        assert_eq!(once.len(), 2, "after {operation}");
        assert_eq!(parts(summaries(&task)), once, "after {operation}");
        actions.split_task(&task.task, None, &report).unwrap();
        assert_eq!(parts(summaries(&task)), once, "again after {operation}");
    }
    assert!(stopped > 0);
}
