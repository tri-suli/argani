//! The failures of the write path: a lock, a read, or a write that does not work stops the action.

use std::fs;
use std::io;
use std::os::unix::fs::PermissionsExt;

use argani_messages::Language;
use argani_platform::lock::Lock;
use serde_json::json;

use super::super::direction::Target;
use super::super::testing::{
    Fixture, environment, finishes_in_child, fixture, found, in_child, now,
};
use super::super::waiting::Answer;
use super::super::waiting::tests::{answer, rounds_used_up};
use super::super::{LinkChange, Reply, SplitReport, Via, long::LongAction};

use super::{Actions, AnswerProblem, Error, Refusal, Write};
use crate::factory::SessionId;
use crate::home::testing::tree;
use crate::home::{self, Event, FoundTask, LinkKind, SplitPart, SplitReason, TaskCode};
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
        (
            Refusal::AcceptanceResultUnrecorded {
                task: task.clone(),
                criterion: "AC-1".to_owned(),
                seconds: 60,
            },
            "acceptance-result-unrecorded",
        ),
        (
            Refusal::NoDiffTaskActive {
                task: task.clone(),
                active: task.clone(),
                title: "Other".to_owned(),
            },
            "no-diff-task-active",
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
fn stops_at_a_snapshot_that_was_not_reserved_or_cannot_be_locked() {
    let fixture = fixture(Folder::spec_approved());
    let actions = fixture.actions();
    let lock = task_lock(&actions);
    let publish = || {
        let write = Write::Snapshot {
            work: fixture.home.root().join("none"),
            ready: Box::new(ready_marker()),
        };
        actions.apply(&fixture.task, &lock, write)
    };
    assert!(matches!(
        publish(),
        Err(Error::Snapshot(snapshot::Error::Invalid { .. }))
    ));
    let projects = fixture.home.root().join("locks/projects");
    fs::remove_dir_all(&projects).unwrap();
    fs::write(&projects, "").unwrap();
    assert!(is_home_error(publish()));
}

#[test]
fn stops_after_its_writes_at_a_ledger_that_cannot_be_read() {
    let fixture = fixture(Folder::spec_approved());
    let ledger = fixture.home.ledger_file();
    fs::write(&ledger, "").unwrap();
    fs::set_permissions(&ledger, fs::Permissions::from_mode(0o200)).unwrap();
    let cancelled = fixture.actions().cancel(&fixture.task, None, Via::Cli);
    assert!(is_home_error(cancelled));
    assert_eq!(fixture.stage(), Stage::Cancelled);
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
    let data = json!({
        "schemaVersion": 1,
        "createdAt": "2026-12-02T10:00:00.000Z",
        "workingDirectory": "/work",
        "projectRoot": "/work",
        "continuesEdited": false,
        "after": [],
    });
    let data = serde_json::from_value(data).unwrap();
    let write = Write::TaskData(Box::new(data));
    assert!(is_home_error(actions.apply(&gone, &lock, write)));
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
    let journal = actions.record_journal(&fixture.task, &Stage::NeedsIntake, &lock);
    assert!(is_home_error(journal));
    drop(lock);
    let cancelled = actions.cancel(&fixture.task, None, Via::Cli);
    assert!(is_home_error(cancelled));
}

fn ready_marker() -> Marker {
    Marker {
        schema_version: snapshot::SCHEMA_VERSION,
        task: "WEB-1".to_owned(),
        work_tree: "/work".into(),
        revision: 0,
        status: Status::Ready,
        work_dir: None,
        created_at: "2026-12-05T10:00:00.000Z".to_owned(),
        size_bytes: None,
        other: serde_json::Map::new(),
    }
}

#[test]
fn reports_a_snapshot_that_cannot_be_removed() {
    let fixture = fixture(Folder::spec_approved());
    let project = fixture.home.project_folder("web");
    fs::create_dir_all(snapshot::snapshot_folder(&project)).unwrap();
    ready_marker().write(&project).unwrap();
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
        "revise-spec" => actions
            .revise(task, Target::Spec, "note", Via::Cli)
            .map(|revised| revised.stage),
        "revise-intent" => actions
            .revise(task, Target::Intent, "note", Via::Cli)
            .map(|revised| revised.stage),
        "answer-note" => {
            let note = answer(Reply::Note("Fix the form.".to_owned()));
            actions.answer(task, &note, &environment())
        }
        "answer-cancel" => actions.answer(task, &answer(Reply::Cancel), &environment()),
        "link" => {
            let retype = LinkChange::Retype(LinkKind::FollowUp);
            actions
                .change_link(task, &retype)
                .map(|_| stage_of(task, actions))
        }
        "split" => {
            let report = SplitReport {
                parts: vec![SplitPart {
                    index: 2,
                    description: "Export".to_owned(),
                    reason: SplitReason::IndependentAreas,
                    after: Vec::new(),
                }],
                ..SplitReport::default()
            };
            actions
                .split_task(task, None, &report)
                .map(|_| stage_of(task, actions))
        }
        "snapshot" => actions
            .create_snapshot(task, None)
            .map(|_| stage_of(task, actions)),
        _ => actions.sync(task, None),
    }
}

fn stage_of(task: &FoundTask, actions: &Actions<'_>) -> Stage {
    actions.current(task).unwrap().stage
}

/// In a child of the tests below: the action that the crash interface stops.
#[test]
fn acts_in_a_child_process() {
    in_child(|actions, task| {
        let action = fs::read_to_string(task.folder.join("wanted")).unwrap();
        run(&action, actions, task).unwrap();
    });
}

/// A specification that waits for its approval.
fn spec_draft() -> Folder {
    let approved = Folder::spec_approved();
    let spec = String::from_utf8(approved.0.files["spec.md"].clone().unwrap()).unwrap();
    let draft = spec.replace("Status: approved by argani on 2026-12-04", "Status: draft");
    approved.with("spec.md", draft)
}

// req: FR-ARC-004 AC 2
#[test]
fn leaves_whole_files_after_a_stop_after_any_file_operation() {
    stop_everywhere([
        ("cancel", Folder::built(&[])),
        ("rework", Folder::clean()),
        ("time-limit", Folder::spec_approved()),
        ("approve", spec_draft()),
        ("sync", Folder::second_round("CHANGES", "PASS")),
    ]);
}

#[test]
fn leaves_whole_files_after_a_stop_in_a_link_a_split_or_a_snapshot() {
    stop_everywhere(["link", "split", "snapshot"].map(|name| (name, Folder::spec_approved())));
}

/// A fixture for `action`, with the `task.json` that the action needs.
fn prepared(action: &str, folder: &Folder) -> Fixture {
    let task = fixture(folder.clone());
    if ["link", "split", "snapshot"].contains(&action) {
        let root = task.home.project("web").unwrap().paths[0].clone();
        fs::write(root.join("a.txt"), "a\n").unwrap();
        let link = (action == "link").then(
            || json!({"code": "WEB-9", "kind": "fix", "detectedBy": "human", "reason": null}),
        );
        let data = json!({
            "schemaVersion": 1, "createdAt": "2026-12-01T10:00:00.000Z",
            "workingDirectory": root, "projectRoot": root, "continues": link,
            "continuesEdited": false, "splitFrom": null, "splitIndex": null,
            "splitReason": null, "after": [], "requestLanguage": null,
        });
        task.put("task.json", &data.to_string());
    }
    if action.starts_with("answer") {
        // Opens the entry that is answered.
        task.actions().sync(&task.task, None).unwrap();
    }
    task
}

/// What an action leaves outside the task folder.
fn outside(task: &Fixture) -> (usize, Option<Status>) {
    let tasks = task.home.task_folders("web").unwrap().len();
    let marker = Marker::read(&task.home.project_folder("web")).unwrap();
    (tasks, marker.map(|marker| marker.status))
}

fn stop_everywhere<const N: usize>(cases: [(&str, Folder); N]) {
    for (action, folder) in cases {
        let folder = folder.with("wanted", action);
        let reference = prepared(action, &folder);
        let (before, old) = (reference.stage(), relative(&reference));
        let outside_before = outside(&reference);
        run(action, &reference.actions(), &reference.task).unwrap();
        let (after, new) = (reference.stage(), relative(&reference));
        let recorded = events(&reference);
        let changed = old != new || outside(&reference) != outside_before;
        assert!(changed, "{action}");
        let mut stopped = 0;
        for operation in 1.. {
            let task = prepared(action, &folder);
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
                // A published snapshot is kept without a write, so the next write of the task
                // records its stage.
                if action != "snapshot" {
                    assert_eq!(events(&task), recorded, "{action} after {operation}");
                }
                assert_eq!(
                    outside(&task),
                    outside(&reference),
                    "{action} after {operation}"
                );
            }
            assert_eq!(task.stage(), after, "{action} after {operation}");
        }
        assert!(stopped > 0, "{action}");
    }
}

/// The files of the Argani home whose content is synced, by their path. Events, locks, and the index
/// are not: they can be lost without a loss of data.
fn durable_files(task: &Fixture) -> std::collections::BTreeMap<String, String> {
    let root = task.home.project("web").unwrap().paths[0].clone();
    let root = root.to_string_lossy().into_owned();
    let mut found = tree(task.home.root());
    found.retain(|path, _| path.is_file());
    let named = found.into_iter().map(|(path, content)| {
        let path = path.strip_prefix(task.home.root()).unwrap();
        let content = String::from_utf8_lossy(&content).replace(&root, "ROOT");
        (path.to_string_lossy().into_owned(), content)
    });
    let kept = named.filter(|(path, _)| {
        let first = path.split('/').next().unwrap_or_default();
        !["events", "locks", "tmp"].contains(&first)
            && !path.starts_with("index.db")
            // Not visible yet, or set aside to be deleted.
            && !path.contains("/.")
            && !path.starts_with('.')
    });
    kept.collect()
}

/// The JSON values of `content` without the times that the real clock gives.
fn values(content: &str) -> Vec<serde_json::Value> {
    let found = serde_json::Deserializer::from_str(content).into_iter();
    let found = found.map(|value| {
        let mut value: serde_json::Value = value.unwrap();
        for time in ["ts", "createdAt"] {
            value.as_object_mut().unwrap().remove(time);
        }
        value
    });
    found.collect()
}

/// The power fails after every file operation of every action: no file that is synced is empty or
/// cut off, and no line of a history or of the ledger is lost but the one that is being written.
#[test]
fn keeps_every_synced_file_whole_when_the_power_fails() {
    use argani_platform::test_interface::lose_power_after;

    for (action, folder) in [
        ("cancel", Folder::built(&[])),
        ("rework", Folder::clean()),
        ("time-limit", Folder::spec_approved()),
        ("approve", spec_draft()),
        ("revise-spec", Folder::built(&[])),
        ("revise-intent", Folder::built(&[])),
        ("answer-note", rounds_used_up()),
        ("answer-cancel", rounds_used_up()),
        ("sync", Folder::second_round("CHANGES", "PASS")),
        ("link", Folder::spec_approved()),
        ("split", Folder::spec_approved()),
        ("snapshot", Folder::spec_approved()),
    ] {
        let reference = prepared(action, &folder);
        let unchanged = durable_files(&reference);
        run(action, &reference.actions(), &reference.task).unwrap();
        let new = durable_files(&reference);
        assert_ne!(unchanged, new, "{action}");
        for operation in 1.. {
            let task = prepared(action, &folder);
            let old = durable_files(&task);
            let actions = task.actions();
            let ended = lose_power_after(task.home.root(), operation, || {
                run(action, &actions, &task.task).unwrap();
                durable_files(&task)
            });
            let left = durable_files(&task);
            for path in old.keys().filter(|path| new.contains_key(*path)) {
                assert!(
                    left.contains_key(path),
                    "{action} after {operation}: {path}"
                );
            }
            for (path, content) in &left {
                let place = format!("{action} after {operation}: {path}: {content:?}");
                let (before, after) = (old.get(path), new.get(path));
                if path.ends_with(".jsonl") {
                    let before = before.map_or("", String::as_str);
                    assert!(content.starts_with(before), "{place}");
                    let lines = values(content);
                    let all = values(after.map_or("", String::as_str));
                    assert!(all.starts_with(&lines), "{place}");
                    assert!(content.is_empty() || content.ends_with('\n'), "{place}");
                } else if path.ends_with("web/snapshot.json") {
                    // Also written while the copy is being made, with a random name.
                    let marker = Marker::read(&task.home.project_folder("web"));
                    assert!(marker.is_ok_and(|marker| marker.is_some()), "{place}");
                } else if path.ends_with(".json") {
                    let found = values(content);
                    let whole = [before, after].into_iter().flatten();
                    let whole = whole.map(|text| values(text)).any(|text| text == found);
                    assert!(whole && !found.is_empty(), "{place}");
                } else {
                    assert!([before, after].contains(&Some(content)), "{place}");
                }
            }
            // Everything that a finished action wrote is synced.
            if let Some(written) = ended {
                assert_eq!(left, written, "{action}");
                break;
            }
        }
    }
}

/// The artifacts of the task, by their path inside its folder.
fn relative(task: &Fixture) -> std::collections::BTreeMap<std::path::PathBuf, String> {
    let root = task.home.project("web").unwrap().paths[0].clone();
    let root = root.to_string_lossy().into_owned();
    task.artifacts()
        .into_iter()
        .map(|(name, content)| {
            let name = name.strip_prefix(&task.task.folder).unwrap().to_owned();
            let content = String::from_utf8_lossy(&content).replace(&root, "ROOT");
            (name, content)
        })
        .collect()
}

/// What the history says, without the times.
fn events(task: &Fixture) -> Vec<Event> {
    let entries = task.history().entries;
    entries.into_iter().map(|entry| entry.event).collect()
}

/// The sources of the crate that are not tests, without their inline test modules.
fn sources(folder: &std::path::Path, found: &mut Vec<(String, String)>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if path.is_dir() {
            sources(&path, found);
        } else if name.ends_with(".rs") && !["tests.rs", "testing.rs"].contains(&name.as_str()) {
            let text = fs::read_to_string(&path).unwrap();
            let code = text
                .split("#[cfg(test)]\nmod tests {")
                .next()
                .unwrap()
                .to_owned();
            let relative = path
                .to_string_lossy()
                .split("/src/")
                .last()
                .unwrap()
                .to_owned();
            found.push((relative, code));
        }
    }
}

/// Every place that writes into a task folder. A new one has to go through the framework; the
/// ones beside it are the writers that are not actions yet.
#[test]
fn writes_task_folders_only_from_the_known_places() {
    let mut found = Vec::new();
    sources(
        &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut found,
    );
    let files_that = |calls: &[&str]| {
        let mut files: Vec<&str> = found
            .iter()
            .filter(|(_, code)| calls.iter().any(|call| code.contains(call)))
            .map(|(file, _)| file.as_str())
            .collect();
        files.sort_unstable();
        files
    };
    assert_eq!(
        files_that(&["History::append(", "History::record_stage(", "data.write("]),
        [
            "actions/framework.rs",
            // The claim and time limit entries of factory steps.
            "factory/claim/mod.rs",
            "factory/time_limit/mod.rs",
        ]
    );
    let writes = [
        "file::write_atomic",
        "file::create_file",
        "file::create_directory",
        "file::rename_directory",
        "file::append_line",
        "fs::write",
        "fs::rename",
        "fs::copy",
        "File::create",
        "OpenOptions",
    ];
    assert_eq!(
        files_that(&writes),
        [
            "actions/framework.rs",
            // Work folders under `tmp/`.
            "actions/long.rs",
            // `board.json` in the home.
            "board/mod.rs",
            "events/hooks.rs",
            "events/mod.rs",
            "factory/claim/activity.rs",
            "factory/claim/mod.rs",
            "home/filesystem.rs",
            "home/history/mod.rs",
            "home/location.rs",
            "home/registry/write.rs",
            // A task folder that nobody sees yet.
            "home/task/create.rs",
            "home/task_data.rs",
            // The folder of the input files, outside the home.
            "input.rs",
            "ledger/mod.rs",
            // The output of a command, in a work folder.
            "runner.rs",
            "snapshot/create.rs",
            "snapshot/store.rs",
        ]
    );
}

type Run = fn(&Fixture, &SessionId) -> super::Result<()>;

/// Every write action on a task, as a factory step where it can be one.
const EVERY_ACTION: [(&str, Run); 8] = [
    ("sync", |task, session| {
        task.actions().sync(&task.task, Some(session)).map(drop)
    }),
    ("approve", |task, session| {
        task.actions()
            .approve(&task.task, Target::Spec, Some(session), &environment())
            .map(drop)
    }),
    ("answer", |task, _| {
        let note = Answer {
            visit: None,
            reply: Reply::Note("Fix it.".to_owned()),
            via: Via::Cli,
        };
        task.actions()
            .answer(&task.task, &note, &environment())
            .map(drop)
    }),
    ("time limit", |task, session| {
        task.actions()
            .change_time_limit(&task.task, Some(session), "45m", "why")
            .map(drop)
    }),
    ("snapshot", |task, session| {
        task.actions()
            .create_snapshot(&task.task, Some(session))
            .map(drop)
    }),
    ("rework", |task, _| {
        task.actions().rework(&task.task, "note").map(drop)
    }),
    ("revise", |task, _| {
        let actions = task.actions();
        actions
            .revise(&task.task, Target::Spec, "note", Via::Cli)
            .map(drop)
    }),
    ("cancel", |task, _| {
        task.actions().cancel(&task.task, None, Via::Cli).map(drop)
    }),
];

/// A claimed task with `task.json`, a snapshot and an activity file.
fn with_every_file(session: &SessionId) -> Fixture {
    let task = fixture(Folder::built(&[]));
    task.claim(session.as_str());
    let root = task.home.project("web").unwrap().paths[0].clone();
    let data = json!({"schemaVersion": 1, "createdAt": "2026-12-05T10:00:00.000Z",
        "workingDirectory": root, "projectRoot": root, "requestLanguage": null,
        "continues": null, "continuesEdited": false, "splitFrom": null, "splitIndex": null,
        "splitReason": null, "after": []});
    task.put("task.json", &data.to_string());
    let actions = task.actions();
    actions.create_snapshot(&task.task, Some(session)).unwrap();
    let activity = json!({"schemaVersion": 1, "agentSession": null,
        "at": "2026-12-05T10:00:00.000Z"});
    fs::write(task.home.activity_file("web", 1), activity.to_string()).unwrap();
    task
}

/// The corpus of a newer schema: a home in use in which one versioned file is one version ahead.
/// The activity file is not here: no action reads more of it than the time.
#[test]
fn stops_on_a_file_of_a_newer_schema_without_changing_it() {
    let session = SessionId::parse("00000000000000000000000000000001").unwrap();
    for name in [
        "home.json",
        "projects/web/project.json",
        "projects/web/tasks/01-a/task.json",
        "projects/web/claims/1.json",
    ] {
        for (action, run) in EVERY_ACTION {
            let task = with_every_file(&session);
            make_newer(&task.home.root().join(name));
            let before = tree(task.home.root());

            let result = run(&task, &session);

            assert!(
                matches!(
                    result,
                    Err(Error::Home(home::Error::HomeSchemaNewer { found: 2, .. }))
                ),
                "{name}, {action}: {result:?}"
            );
            assert_eq!(tree(task.home.root()), before, "{name}, {action}");
        }
    }
}

/// The files of a snapshot concern the actions that make, use or remove it.
#[test]
fn leaves_a_snapshot_of_a_newer_schema_as_it_is() {
    let session = SessionId::parse("00000000000000000000000000000001").unwrap();
    for name in [
        "projects/web/snapshot.json",
        "projects/web/snapshot/manifest.json",
    ] {
        for (action, run) in EVERY_ACTION {
            let task = with_every_file(&session);
            let file = task.home.root().join(name);
            make_newer(&file);
            let before = fs::read(&file).unwrap();

            let result = run(&task, &session);

            // Only an action that ends the task may take the whole snapshot away.
            if action != "cancel" {
                assert_eq!(fs::read(&file).unwrap(), before, "{name}, {action}");
            }
            assert!(
                !matches!(
                    result,
                    Err(Error::Home(home::Error::HomeFileInvalid { .. }))
                        | Err(Error::Snapshot(snapshot::Error::Invalid { .. }))
                ),
                "{name}, {action}: {result:?}"
            );
        }
    }
}

fn make_newer(file: &std::path::Path) {
    let mut value: serde_json::Value = serde_json::from_slice(&fs::read(file).unwrap()).unwrap();
    value["schemaVersion"] = json!(2);
    fs::write(file, value.to_string()).unwrap();
}

#[test]
fn records_the_column_that_the_board_shows_for_each_kind_of_task() {
    let states = [
        Folder::new(),
        Folder::intent_approved(),
        Folder::spec_approved(),
        Folder::built(&[]),
        Folder::built(&[]).reviewed(1, "PASS", "PASS"),
        Folder::second_round("CHANGES", "PASS"),
        Folder::clean(),
        Folder::new().with("cancel.md", "# Cancelled: not needed\n"),
    ];
    let mut columns = std::collections::BTreeSet::new();
    for files in states {
        let task = fixture(files);
        let actions = task.actions();
        match actions.sync(&task.task, None) {
            Ok(_) => {}
            // A closed task is not synchronised; what an action records of it is.
            Err(Error::Refused(Refusal::TaskClosed { .. })) => {
                let lock = task_lock(&actions);
                actions.record_stage(&task.task, &lock).unwrap();
            }
            Err(error) => panic!("{error:?}"),
        }
        let recorded = task.history().entries.into_iter().rev();
        let recorded = recorded.filter_map(|entry| match entry.event {
            Event::Stage { column, .. } => Some(json!(column)),
            _ => None,
        });
        let recorded = recorded.take(1).next().unwrap();

        let board = crate::board::compute(&task.home, now(), Language::En).unwrap();

        let shown = board.projects[0].tasks[0].column;
        assert_eq!(recorded, json!(shown));
        columns.insert(shown);
    }
    assert!(columns.len() >= 6, "{columns:?}");
}
