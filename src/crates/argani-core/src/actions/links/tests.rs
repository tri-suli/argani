use std::collections::BTreeMap;
use std::fs;

use argani_messages::Language;
use argani_platform::test_interface::stop_after;
use serde_json::json;

use super::super::testing::{Fixture, fixture, now, refusal};
use super::*;
use crate::actions::{Error, Refusal, Via};
use crate::board;
use crate::home::testing::tree;
use crate::home::{NewLink, NewTask};
use crate::stage::tests::{Folder, decision, handover};

fn origin() -> TaskCode {
    TaskCode::parse("WEB-2").unwrap()
}

fn done() -> Folder {
    Folder::clean()
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1))
}

fn data(created: &str) -> String {
    serde_json::json!({
        "schemaVersion": 1, "createdAt": created, "workingDirectory": "/work",
        "projectRoot": "/work", "continues": null, "continuesEdited": false,
        "splitFrom": null, "splitIndex": null, "splitReason": null, "after": [],
        "requestLanguage": null,
    })
    .to_string()
}

/// `WEB-1` in the state of `files`, and a Done `WEB-2`.
fn linked(files: Folder) -> Fixture {
    let task = fixture(files.with("task.json", data("2026-12-02T10:00:00.000Z")));
    let folder = task.home.tasks_folder("web").join("02-b");
    let origin = done().with("task.json", data("2026-12-01T10:00:00.000Z"));
    for (name, content) in &origin.0.files {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content.as_deref().unwrap()).unwrap();
    }
    task
}

fn continues(task: &Fixture) -> (Option<(String, LinkKind)>, bool) {
    let data = TaskData::read(&task.task.folder, &task.task.code).unwrap();
    let link = data.continues.map(|link| (link.code, link.kind));
    (link, data.continues_edited)
}

fn links(task: &Fixture) -> usize {
    let entries = task.history().entries;
    entries
        .iter()
        .filter(|entry| matches!(entry.event, Event::Link { .. }))
        .count()
}

fn failure<T: std::fmt::Debug>(result: Result<T>) -> home::Error {
    match result {
        Err(Error::Home(error)) => error,
        other => panic!("{other:?}"),
    }
}

#[test]
fn adds_a_link_of_a_done_task_once() {
    let task = linked(done());
    let actions = task.actions();
    let add = LinkChange::Add {
        origin: origin(),
        kind: LinkKind::Fix,
    };
    assert!(actions.change_link(&task.task, &add).unwrap());
    assert_eq!(
        continues(&task),
        (Some(("WEB-2".to_owned(), LinkKind::Fix)), true)
    );
    assert_eq!(links(&task), 1);
    let before = task.tree();
    let again = failure(actions.change_link(&task.task, &add));
    assert!(matches!(again, home::Error::TaskLinkExists { .. }));
    assert_eq!(task.tree(), before);
    let same = LinkChange::Retype(LinkKind::Fix);
    assert!(!actions.change_link(&task.task, &same).unwrap());
    assert_eq!(task.tree(), before);
}

#[test]
fn records_a_change_stopped_after_any_file_operation_only_once() {
    let add = LinkChange::Add {
        origin: origin(),
        kind: LinkKind::Fix,
    };
    let mut without_task_data = 0;
    for operation in 1.. {
        let task = linked(done());
        let actions = task.actions();
        if stop_after(operation, || actions.change_link(&task.task, &add)).is_some() {
            break;
        }
        if continues(&task).0.is_none() {
            without_task_data += usize::from(links(&task) == 1);
            assert!(actions.change_link(&task.task, &add).unwrap());
        }
        assert_eq!(links(&task), 1, "after {operation}");
        assert_eq!(
            continues(&task),
            (Some(("WEB-2".to_owned(), LinkKind::Fix)), true)
        );
    }
    // Some stops fell between the history entry and `task.json`.
    assert!(without_task_data > 0);
}

#[test]
fn keeps_a_corrected_link_from_being_recognised_again() {
    let task = linked(Folder::spec_approved());
    let actions = task.actions();
    let report = actions
        .record_detected_link(&task.task, None, &origin(), LinkKind::FollowUp, "same page")
        .unwrap();
    assert!(matches!(report, LinkReport::Recorded), "{report:?}");
    assert!(!continues(&task).1);
    let retype = LinkChange::Retype(LinkKind::Fix);
    assert!(actions.change_link(&task.task, &retype).unwrap());
    let other = LinkChange::Remove(TaskCode::parse("WEB-11").unwrap());
    let missing = failure(actions.change_link(&task.task, &other));
    assert!(matches!(missing, home::Error::TaskLinkNotFound));
    // The folder of the origin is not needed to take the link away.
    fs::remove_dir_all(task.home.tasks_folder("web").join("02-b")).unwrap();
    let remove = LinkChange::Remove(origin());
    assert!(actions.change_link(&task.task, &remove).unwrap());
    assert_eq!(continues(&task), (None, true));
    assert_eq!(links(&task), 3);
    // What a person took away is not recognised again.
    let again = actions
        .record_detected_link(&task.task, None, &origin(), LinkKind::Fix, "same page")
        .unwrap();
    assert!(!matches!(again, LinkReport::Recorded), "{again:?}");
    assert_eq!(continues(&task), (None, true));
}

// req: FR-BRD-010 AC 5
#[test]
fn rejects_a_report_of_an_origin_that_cannot_be_continued() {
    let task = linked(Folder::spec_approved());
    let actions = task.actions();
    let report = |origin: &TaskCode, reason| {
        actions
            .record_detected_link(&task.task, None, origin, LinkKind::Fix, reason)
            .unwrap()
    };
    let rejected = |report| matches!(report, LinkReport::Rejected(_));
    assert!(rejected(report(&origin(), " ")));
    assert!(rejected(report(&task.task.code.clone(), "self")));
    let cancelled = task.home.tasks_folder("web").join("02-b/cancel.md");
    fs::write(cancelled, "x\n").unwrap();
    assert!(rejected(report(&origin(), "same page")));
    assert_eq!(continues(&task), (None, false));
    assert_eq!(links(&task), 0);
}

#[test]
fn writes_no_detected_link_on_a_closed_task() {
    let task = linked(done());
    let actions = task.actions();
    let result =
        actions.record_detected_link(&task.task, None, &origin(), LinkKind::Fix, "same page");
    assert!(matches!(refusal(result), Refusal::TaskClosed { .. }));
}

// req: FR-ART-020 AC 4
#[test]
fn changes_the_kind_of_a_link_of_a_cancelled_or_done_task() {
    let link = serde_json::json!({
        "code": "WEB-2", "kind": "fix", "detectedBy": "human", "reason": null,
    });
    for (folder, expected) in [
        (
            Folder::spec_approved().with("cancel.md", "x\n"),
            Stage::Cancelled,
        ),
        (done(), Stage::Done),
    ] {
        let task = linked(folder);
        let data = data("2026-12-02T10:00:00.000Z")
            .replace("\"continues\":null", &format!("\"continues\":{link}"));
        task.put("task.json", &data);
        let before = task.artifacts();
        let retype = LinkChange::Retype(LinkKind::FollowUp);
        assert!(task.actions().change_link(&task.task, &retype).unwrap());
        assert_eq!(task.stage(), expected);
        let after = task.artifacts();
        let changed: Vec<_> = after
            .iter()
            .filter(|(name, content)| before.get(*name) != Some(*content))
            .map(|(name, _)| name.file_name().unwrap().to_owned())
            .collect();
        assert_eq!(changed, ["task.json"]);
        assert_eq!(links(&task), 1);
    }
}

#[test]
fn keeps_the_link_that_a_task_has_and_reports_damaged_task_data() {
    let task = linked(Folder::spec_approved());
    let report = || {
        let actions = task.actions();
        actions.record_detected_link(&task.task, None, &origin(), LinkKind::Fix, "same page")
    };
    assert!(matches!(report().unwrap(), LinkReport::Recorded));
    assert!(matches!(report().unwrap(), LinkReport::Kept));
    task.put("task.json", "damaged");
    assert!(matches!(
        failure(report()),
        home::Error::TaskDataInvalid { .. }
    ));
}

/// What the board says about `WEB-2`: who continues it and how many of them fix it.
fn continued(task: &Fixture) -> (Vec<(String, bool)>, usize) {
    let board = board::compute(&task.home, now(), Language::En).unwrap();
    let mut tasks = board.projects.iter().flat_map(|project| &project.tasks);
    let found = tasks
        .find(|found| found.code.as_deref() == Some("WEB-2"))
        .unwrap();
    let by = found.continued_by.iter();
    let by = by.map(|link| (link.code.clone(), link.cancelled)).collect();
    (by, found.metrics.fix_tasks)
}

/// A task that `--fixes WEB-2` creates.
fn fix(task: &Fixture) -> FoundTask {
    let root = task.home.project("web").unwrap().paths[0].clone();
    let actions = task.actions();
    let tasks = task
        .home
        .lock_tasks(actions.locks, actions.holder, "web")
        .unwrap();
    let new = NewTask {
        request: "Fix the total",
        working_directory: &root,
        project_root: &root,
        link: NewLink::Fixes {
            origin: &origin(),
            is_done: &|_| true,
        },
    };
    tasks.prepare(&new).unwrap().publish().unwrap().0
}

// req: FR-BRD-010 AC 4
#[test]
fn shows_a_fix_on_its_origin_until_the_fix_is_cancelled() {
    let task = linked(Folder::spec_approved());
    let origin_folder = task.home.tasks_folder("web").join("02-b");
    let before = tree(&origin_folder);
    let new = fix(&task);
    let data = TaskData::read(&new.folder, &new.code).unwrap();
    let link = data.continues.unwrap();
    assert_eq!(
        (link.code.as_str(), link.kind, link.detected_by),
        ("WEB-2", LinkKind::Fix, Some(DetectedBy::Human))
    );
    assert_eq!(tree(&origin_folder), before);
    let code = new.code.to_string();
    assert_eq!(continued(&task), (vec![(code.clone(), false)], 1));
    task.actions().cancel(&new, None, Via::Cli).unwrap();
    assert_eq!(continued(&task), (vec![(code, true)], 0));
}

// Two `link` entries here means the two `by: human` ones; the report of `intake` has its own.
#[test]
fn corrects_a_detected_link_and_never_gets_it_back() {
    let task = linked(Folder::spec_approved());
    let actions = task.actions();
    let report = || {
        let kind = LinkKind::FollowUp;
        actions.record_detected_link(&task.task, None, &origin(), kind, "same page")
    };
    assert!(matches!(report().unwrap(), LinkReport::Recorded));
    let retype = LinkChange::Retype(LinkKind::Fix);
    assert!(actions.change_link(&task.task, &retype).unwrap());
    assert_eq!(
        continues(&task),
        (Some(("WEB-2".to_owned(), LinkKind::Fix)), true)
    );
    assert_eq!(continued(&task).1, 1);
    let remove = LinkChange::Remove(origin());
    assert!(actions.change_link(&task.task, &remove).unwrap());
    assert_eq!(continues(&task), (None, true));
    assert_eq!(continued(&task).1, 0);
    assert!(matches!(report().unwrap(), LinkReport::Kept));
    assert_eq!(continues(&task), (None, true));
    let entries = task.history().entries;
    let by_human = entries.iter().filter(|entry| {
        matches!(
            entry.event,
            Event::Link {
                by: DetectedBy::Human,
                ..
            }
        )
    });
    assert_eq!(by_human.count(), 2);
}

#[test]
fn records_a_reported_follow_up_without_asking_anybody() {
    let task = linked(Folder::spec_approved());
    let actions = task.actions();
    let stage = task.stage();
    let kind = LinkKind::FollowUp;
    actions
        .record_detected_link(&task.task, None, &origin(), kind, "same page")
        .unwrap();
    let data = TaskData::read(&task.task.folder, &task.task.code).unwrap();
    let link = data.continues.unwrap();
    assert_eq!(
        (link.kind, link.detected_by, link.reason.as_deref()),
        (kind, Some(DetectedBy::Intake), Some("same page"))
    );
    assert_eq!(task.stage(), stage);
    assert!(!task.has("needs-human.md"));
}

// req: FR-BRD-010 AC 5
#[test]
fn records_a_link_to_a_done_task_that_the_recent_list_no_longer_has() {
    let task = linked(Folder::spec_approved());
    let done_at = json!({
        "ts": "2026-12-04T10:00:00.000Z", "schemaVersion": 1, "kind": "stage",
        "stage": "done", "column": "Done", "reason": null,
    });
    for number in 3..8 {
        let folder = task
            .home
            .tasks_folder("web")
            .join(format!("0{number}-newer"));
        let newer = done().with("history.jsonl", format!("{done_at}\n"));
        for (name, content) in &newer.0.files {
            let path = folder.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content.as_deref().unwrap()).unwrap();
        }
    }
    let summaries = BTreeMap::new();
    let recent = board::recent_done(&task.home, "web", &summaries, now(), Language::En).unwrap();
    assert_eq!(recent.len(), 5);
    assert!(recent.iter().all(|found| found.code != "WEB-2"));
    let report = task
        .actions()
        .record_detected_link(&task.task, None, &origin(), LinkKind::Fix, "same page")
        .unwrap();
    assert!(matches!(report, LinkReport::Recorded), "{report:?}");
}
