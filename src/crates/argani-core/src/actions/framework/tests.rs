//! The failures of the write path: a lock, a read, or a write that does not work stops the action.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;

use argani_platform::lock::Lock;

use super::super::direction::Target;
use super::super::testing::{Fixture, environment, finishes_in_child, fixture, found, in_child};
use super::super::{Via, long::LongAction};
use super::{Actions, AnswerProblem, Error, Refusal, Write};
use crate::home::{self, Event, FoundTask, TaskCode};
use crate::snapshot::{self, Marker, Status};
use crate::stage::tests::Folder;
use crate::stage::{Column, Stage, TaskProblem};

fn is_home_error<T: std::fmt::Debug>(result: super::Result<T>) -> bool {
    matches!(result, Err(Error::Home(_)))
}

fn task_lock<'a>(actions: &'a Actions<'_>) -> argani_platform::lock::LockGuard<'a> {
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 1,
    };
    actions.acquire(&lock).unwrap()
}

fn quick(fixture: &Fixture) -> super::Result<Stage> {
    fixture.actions().long_action(
        &fixture.task,
        &LongAction {
            name: "run",
            ..LongAction::default()
        },
        |_, _| Ok(()),
        |_| Ok(()),
        |_, ()| Ok(Default::default()),
    )
}

#[test]
fn names_each_refusal_with_its_catalog_entry() {
    let task = TaskCode::parse("WEB-1").unwrap();
    let column = Column::Spec;
    let cancelled = false;
    let refusals = [
        (
            Refusal::TaskClosed {
                task: task.clone(),
                cancelled,
            },
            "task-closed",
        ),
        (
            Refusal::NotAllowed {
                task: task.clone(),
                column,
            },
            "action-not-allowed",
        ),
        (
            Refusal::ReworkNoReview { task: task.clone() },
            "rework-no-review",
        ),
        (Refusal::NoteMissing, "usage"),
        (
            Refusal::TimeLimitReasonMissing { task: task.clone() },
            "time-limit-reason-missing",
        ),
        (
            Refusal::Unreadable {
                task: task.clone(),
                problem: TaskProblem::ConfigUnreadable,
            },
            "task-unreadable",
        ),
        (
            Refusal::NotWaiting {
                task: task.clone(),
                column,
            },
            "task-not-waiting",
        ),
        (
            Refusal::AnswerInvalid {
                question: 1,
                problem: AnswerProblem::Form,
            },
            "answer-invalid",
        ),
        (Refusal::ActionRunning { task }, "action-running"),
        (Refusal::Violations(Vec::new()), "artifact-invalid"),
    ];
    for (refusal, key) in refusals {
        assert_eq!(refusal.key().name(), key);
    }
    let failure = snapshot::Error::DiffTimeout;
    assert!(matches!(Error::from(failure), Error::Snapshot(_)));
    let failure = home::Error::SlugNotDerivable;
    assert!(matches!(Error::from(failure), Error::Home(_)));
}

#[test]
fn stops_at_a_lock_that_cannot_be_opened() {
    let fixture = fixture(Folder::spec_approved());
    let locks = fixture.home.root().join("locks");
    fs::create_dir_all(&locks).unwrap();
    fs::write(locks.join("work"), "").unwrap();
    assert!(is_home_error(quick(&fixture)));
    fs::remove_dir_all(&locks).unwrap();
    fs::write(&locks, "").unwrap();
    assert!(is_home_error(quick(&fixture)));
    let cancelled = fixture.actions().cancel(&fixture.task, None, Via::Cli);
    assert!(is_home_error(cancelled));
}

#[test]
fn stops_at_a_task_or_a_work_folder_that_cannot_be_used() {
    let fixture = fixture(Folder::spec_approved());
    let mut gone = found(&fixture.home);
    gone.folder = gone.folder.with_file_name("02-none");
    let actions = fixture.actions();
    assert!(is_home_error(actions.cancel(&gone, None, Via::Cli)));
    assert!(is_home_error(actions.long_action(
        &gone,
        &LongAction {
            name: "run",
            ..LongAction::default()
        },
        |_, _| Ok(()),
        |_| Ok(()),
        |_, ()| Ok(Default::default()),
    )));
    let lock = task_lock(&actions);
    assert!(is_home_error(actions.record_stage(&gone, &lock)));
    drop(lock);
    fs::write(fixture.home.root().join("tmp"), "").unwrap();
    assert!(is_home_error(quick(&fixture)));
}

#[test]
fn stops_at_a_write_that_fails() {
    let fixture = fixture(Folder::spec_approved());
    let actions = fixture.actions();
    let lock = task_lock(&actions);
    let folder = |name: &str| Write::Folder(name.to_owned());
    let file = |name: &str| Write::File {
        name: name.to_owned(),
        content: Vec::new(),
    };
    let moved = |from: &str, to: &str| Write::Move {
        from: from.to_owned(),
        to: to.to_owned(),
    };
    for write in [
        file("../outside"),
        file("intent.md/under"),
        folder("../outside"),
        folder("intent.md/under"),
        moved("../outside", "a"),
        moved("spec.md", "../outside"),
        moved("none", "a"),
    ] {
        assert!(is_home_error(actions.apply(&fixture.task, &lock, write)));
    }
    let history = fixture.task.folder.join("history.jsonl");
    fs::create_dir(&history).unwrap();
    let notice = Write::Event(Event::BuildStarted);
    assert!(is_home_error(actions.apply(&fixture.task, &lock, notice)));
    assert!(is_home_error(actions.record_stage(&fixture.task, &lock)));
    drop(lock);
    let cancelled = actions.cancel(&fixture.task, None, Via::Cli);
    assert!(is_home_error(cancelled));
}

#[test]
fn reports_a_snapshot_that_cannot_be_removed() {
    let fixture = fixture(Folder::spec_approved());
    let project = fixture.home.project_folder("web");
    fs::create_dir_all(snapshot::snapshot_folder(&project)).unwrap();
    let marker = Marker {
        schema_version: snapshot::SCHEMA_VERSION,
        task: "WEB-1".to_owned(),
        work_tree: "/work".into(),
        revision: 0,
        status: Status::Ready,
        work_dir: None,
        created_at: "2026-12-05T10:00:00.000Z".to_owned(),
        size_bytes: None,
        other: serde_json::Map::new(),
    };
    marker.write(&project).unwrap();
    let mode = |mode| fs::set_permissions(&project, fs::Permissions::from_mode(mode));
    mode(0o500).unwrap();
    let result = fixture.actions().cancel(&fixture.task, None, Via::Cli);
    mode(0o700).unwrap();
    assert!(
        matches!(result, Err(Error::Snapshot(snapshot::Error::Io { source, .. }))
            if source.kind() == io::ErrorKind::PermissionDenied)
    );
    // `cancel.md` came first, so the task is cancelled all the same.
    assert_eq!(fixture.stage(), Stage::Cancelled);
}

#[test]
fn writes_nothing_in_a_home_of_a_newer_argani() {
    let fixture = fixture(Folder::spec_approved());
    let home = fixture.home.root().join("home.json");
    fs::write(&home, "{\"schemaVersion\":99}").unwrap();
    let before = fixture.tree();
    let cancelled = fixture.actions().cancel(&fixture.task, None, Via::Cli);
    assert!(is_home_error(cancelled));
    assert!(is_home_error(quick(&fixture)));
    assert_eq!(fixture.tree(), before);
}

#[test]
fn records_the_column_of_a_task_that_waits_for_its_decision() {
    let fixture = fixture(Folder::built(&[]).reviewed(1, "PASS", "PASS"));
    let actions = fixture.actions();
    let lock = task_lock(&actions);
    let stage = actions.record_stage(&fixture.task, &lock).unwrap();
    assert_eq!(stage.column(), Column::Approve);
}

/// The actions of the test below, by the name that the child finds in the task folder.
fn run(action: &str, actions: &Actions<'_>, task: &FoundTask) -> super::Result<Stage> {
    match action {
        "cancel" => actions.cancel(task, None, Via::Cli),
        "time-limit" => actions.change_time_limit(task, None, "45m", "more work"),
        "rework" => actions.rework(task, "Use one column"),
        "approve" => actions.approve(task, Target::Spec, None, &environment()),
        _ => actions.sync(task, None),
    }
}

/// In a child of the test below: the action that the crash interface stops.
#[test]
fn acts_in_a_child_process() {
    in_child(|actions, task| {
        let action = fs::read_to_string(task.folder.join("wanted")).unwrap();
        run(&action, actions, task).unwrap();
    });
}

// req: FR-ARC-004 AC 2
#[test]
fn leaves_whole_files_after_a_stop_after_any_file_operation() {
    let draft = String::from_utf8(Folder::spec_approved().0.files["spec.md"].clone().unwrap())
        .unwrap()
        .replace("Status: approved by argani on 2026-12-04", "Status: draft");
    for (action, folder) in [
        ("cancel", Folder::built(&[])),
        ("rework", Folder::clean()),
        ("time-limit", Folder::spec_approved()),
        ("approve", Folder::spec_approved().with("spec.md", draft)),
        ("sync", Folder::second_round("CHANGES", "PASS")),
    ] {
        let folder = folder.with("wanted", action);
        let reference = fixture(folder.clone());
        let (before, old) = (reference.stage(), relative(&reference));
        run(action, &reference.actions(), &reference.task).unwrap();
        let (after, new) = (reference.stage(), relative(&reference));
        let recorded = events(&reference);
        assert_ne!(old, new, "{action}");
        let mut stopped = 0;
        for operation in 1.. {
            let task = fixture(folder.clone());
            let child = "actions::framework::tests::acts_in_a_child_process";
            if finishes_in_child(&task, child, operation) {
                break;
            }
            stopped += 1;
            let stage = task.stage();
            assert!(
                stage == before || stage == after,
                "{action} after {operation}: {stage:?}"
            );
            for (name, content) in relative(&task) {
                if !name.to_string_lossy().contains(".tmp-") {
                    assert!(
                        old.get(&name) == Some(&content) || new.get(&name) == Some(&content),
                        "{action} after {operation}: {name:?}"
                    );
                }
            }
            if stage == before {
                run(action, &task.actions(), &task.task).unwrap();
                // shortcut: a `cancel` or `rework` that stopped after its file is not run
                // again, so its history is not compared.
                assert_eq!(events(&task), recorded, "{action} after {operation}");
            }
            assert_eq!(task.stage(), after, "{action} after {operation}");
        }
        assert!(stopped > 0, "{action}");
    }
}

/// The artifacts of the task, by their path inside its folder.
fn relative(task: &Fixture) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
    task.artifacts()
        .into_iter()
        .map(|(name, content)| {
            let name = name.strip_prefix(&task.task.folder).unwrap().to_owned();
            (name, content)
        })
        .collect()
}

/// What the history says, without the times.
fn events(task: &Fixture) -> Vec<Event> {
    let entries = task.history().entries;
    entries.into_iter().map(|entry| entry.event).collect()
}
