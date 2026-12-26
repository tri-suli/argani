use std::fs;

use super::super::testing::{Fixture, fixture, refusal};
use super::*;
use crate::actions::{Error, Refusal};
use crate::home::{self, SplitAfter, SplitReason};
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
