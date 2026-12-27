use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use argani_platform::lock::ActionLocks;

use serde_json::{Value, json};

use super::super::testing::{
    Fixture, finishes_in_child, fixture, fixture_with, in_child, now, refusal,
};
use super::*;
use crate::actions::{Error, Target, Via};
use crate::home::{self, testing::locks};
use crate::stage::tests::{Folder, decision, handover};

/// A task with a project folder of one file, without a diff command.
fn task() -> Fixture {
    of(fixture(Folder::spec_approved()))
}

fn of(task: Fixture) -> Fixture {
    let root = root(&task);
    fs::write(root.join("a.txt"), "a\n").unwrap();
    let data = json!({
        "schemaVersion": 1, "createdAt": "2026-12-01T10:00:00.000Z",
        "workingDirectory": root, "projectRoot": root, "continues": null,
        "continuesEdited": false, "splitFrom": null, "splitIndex": null,
        "splitReason": null, "after": [], "requestLanguage": null,
    });
    task.put("task.json", &data.to_string());
    task
}

fn root(task: &Fixture) -> PathBuf {
    task.home.project("web").unwrap().paths[0].clone()
}

fn project_folder(task: &Fixture) -> PathBuf {
    task.home.project_folder("web")
}

fn marker(task: &Fixture) -> Option<Marker> {
    Marker::read(&project_folder(task)).unwrap()
}

fn builder_runs(task: &Fixture, revision: u32) {
    let at = "2026-12-05T10:00:00.000Z";
    let run = json!({
        "run": 1, "role": "builder", "agent": "argani:builder", "mode": null, "paths": null,
        "scope": null, "criteria": null, "stage": "needs-build", "round": null,
        "revision": revision, "model": null, "startedAt": at, "returnCount": 0, "write": [],
    });
    let claim = json!({
        "schemaVersion": 1, "session": "a".repeat(32), "agentSession": null, "claimedAt": at,
        "lastActivityAt": at, "hookCheckedAt": at, "waiting": false, "waitUntil": null,
        "runningAgents": [run],
    });
    let file = task.home.claim_file("web", 1);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, claim.to_string()).unwrap();
}

/// A snapshot entry of another task or of a stopped run.
fn reservation(task: &Fixture, code: &str) {
    let marker = Marker {
        schema_version: snapshot::SCHEMA_VERSION,
        task: code.to_owned(),
        work_tree: root(task),
        revision: 0,
        status: Status::Reserved,
        work_dir: Some("0123456789abcdef".to_owned()),
        created_at: "2026-12-05T10:00:00.000Z".to_owned(),
        size_bytes: None,
        other: serde_json::Map::new(),
    };
    marker.write(&project_folder(task)).unwrap();
}

fn create_as(task: &Fixture, session: &str) -> Result<SnapshotOutcome> {
    let session = SessionId::parse(session).unwrap();
    task.actions().create_snapshot(&task.task, Some(&session))
}

fn create(task: &Fixture) -> Result<SnapshotOutcome> {
    let actions = task.actions();
    let outcome = actions.create_snapshot(&task.task, None);
    actions.after_output().unwrap();
    outcome
}

fn created() -> SnapshotOutcome {
    SnapshotOutcome::Created { recreated: false }
}

fn left_behind(task: &Fixture) -> Vec<String> {
    let entries = fs::read_dir(project_folder(task)).unwrap().flatten();
    entries
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with(".trash-"))
        .collect()
}

// req: FR-BRD-021 AC 1
#[test]
fn publishes_a_snapshot_and_keeps_a_usable_one() {
    let task = task();
    assert_eq!(create(&task).unwrap(), created());
    let folder = snapshot::snapshot_folder(&project_folder(&task));
    assert_eq!(
        fs::read_to_string(folder.join("files/a.txt")).unwrap(),
        "a\n"
    );
    assert!(folder.join("manifest.json").exists());
    let found = marker(&task).unwrap();
    assert_eq!(
        (found.task.as_str(), found.status),
        ("WEB-1", Status::Ready)
    );
    assert_eq!((found.size_bytes, found.work_dir), (Some(2), None));
    assert_eq!(fs::read_dir(root(&task)).unwrap().count(), 1);
    fs::write(root(&task).join("a.txt"), "b\n").unwrap();
    assert_eq!(create(&task).unwrap(), SnapshotOutcome::Kept);
    assert_eq!(
        fs::read_to_string(folder.join("files/a.txt")).unwrap(),
        "a\n"
    );
}

// req: FR-BRD-021 AC 6
#[test]
fn works_on_one_task_of_a_project_at_a_time() {
    let task = task();
    let other = task.home.tasks_folder("web").join("02-b");
    fs::create_dir_all(&other).unwrap();
    fs::write(other.join("request.md"), "# Request: Other\n").unwrap();
    reservation(&task, "WEB-2");
    let refused = refusal(create(&task));
    assert!(
        matches!(refused, Refusal::NoDiffTaskActive { .. }),
        "{refused:?}"
    );
    assert_eq!(marker(&task).unwrap().task, "WEB-2");
    fs::remove_dir_all(&other).unwrap();
    assert_eq!(create(&task).unwrap(), created());
    assert_eq!(marker(&task).unwrap().task, "WEB-1");

    // A Done task does not hold the project either.
    let done = Folder::clean()
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1));
    for (name, content) in &done.0.files {
        let path = other.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content.as_deref().unwrap()).unwrap();
    }
    reservation(&task, "WEB-2");
    assert_eq!(create(&task).unwrap(), created());
    assert_eq!(marker(&task).unwrap().task, "WEB-1");
}

// req: FR-BRD-021 AC 5
#[test]
fn takes_over_the_reservation_that_a_stopped_run_left() {
    let task = task();
    let other = task.another("Second");
    reservation(&task, "WEB-1");
    let old = task.home.root().join("tmp/0123456789abcdef");
    fs::create_dir_all(&old).unwrap();
    let meanwhile = refusal(task.actions().create_snapshot(&other, None));
    assert!(
        matches!(meanwhile, Refusal::NoDiffTaskActive { .. }),
        "{meanwhile:?}"
    );
    assert_eq!(create(&task).unwrap(), created());
    assert!(!old.exists());
    assert_eq!(left_behind(&task), Vec::<String>::new());
}

#[test]
fn releases_the_reservation_when_the_work_fails() {
    let task = task();
    let secret = root(&task).join("b.txt");
    fs::write(&secret, "b\n").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    let result = create(&task);
    assert!(matches!(result, Err(Error::Snapshot(_))), "{result:?}");
    assert_eq!(marker(&task), None);
    assert_eq!(
        fs::read_dir(task.home.root().join("tmp")).unwrap().count(),
        0
    );
}

// req: FR-BRD-021 AC 10
#[test]
fn does_not_remake_a_snapshot_once_the_build_of_the_revision_has_run() {
    let task = task();
    create(&task).unwrap();
    task.put("revisions/1/revise-note.md", "x\n");
    assert_eq!(marker(&task).unwrap().revision, 0);
    let manifest = snapshot::snapshot_folder(&project_folder(&task)).join("manifest.json");
    fs::remove_file(&manifest).unwrap();
    builder_runs(&task, 1);
    let before = marker(&task);
    let result = create(&task);
    assert!(
        matches!(
            result,
            Err(Error::Snapshot(snapshot::Error::Invalid { .. }))
        ),
        "{result:?}"
    );
    assert!(!manifest.exists());
    assert_eq!(marker(&task), before);
}

// req: FR-BRD-021 AC 11
#[test]
fn warns_when_the_changes_of_an_earlier_build_are_left_out() {
    let task = task();
    create(&task).unwrap();
    builder_runs(&task, 0);
    task.put("revisions/1/revise-note.md", "x\n");
    let manifest = snapshot::snapshot_folder(&project_folder(&task)).join("manifest.json");
    fs::write(manifest, "damaged").unwrap();
    assert_eq!(
        create(&task).unwrap(),
        SnapshotOutcome::Created { recreated: true }
    );
    assert!(task.history().entries.iter().any(|entry| matches!(
        &entry.event,
        Event::Notice { key, .. } if key == "snapshot-recreated"
    )));
    assert_eq!(marker(&task).unwrap().revision, 1);
    assert_eq!(left_behind(&task), Vec::<String>::new());
}

#[test]
fn makes_no_snapshot_for_a_project_with_a_diff_command_or_a_closed_task() {
    let setting: Value = json!({"diffCommand": "git diff"});
    let diffed = of(fixture_with(Folder::spec_approved(), setting));
    let refused = refusal(create(&diffed));
    assert!(matches!(refused, Refusal::NotAllowed { .. }), "{refused:?}");
    assert_eq!(marker(&diffed), None);
    let closed = task();
    closed.put("cancel.md", "x\n");
    assert!(matches!(
        refusal(create(&closed)),
        Refusal::TaskClosed { .. }
    ));
    assert_eq!(marker(&closed), None);
}

#[test]
fn releases_only_its_own_reservation() {
    let task = task();
    reservation(&task, "WEB-2");
    let other = marker(&task).unwrap();
    let ours = Marker {
        task: "WEB-1".to_owned(),
        ..other.clone()
    };
    let actions = task.actions();
    actions.release(&task.task, &ours).unwrap();
    assert_eq!(marker(&task), Some(other.clone()));
    // Nor the reservation of another run of the same task.
    let of_another_run = Marker {
        work_dir: Some("fedcba9876543210".to_owned()),
        ..other.clone()
    };
    actions.release(&task.task, &of_another_run).unwrap();
    assert_eq!(marker(&task), Some(other.clone()));
    actions.release(&task.task, &other).unwrap();
    assert_eq!(marker(&task), None);
}

#[test]
fn creates_and_keeps_a_snapshot_only_for_the_session_that_holds_the_task() {
    let task = task();
    task.claim(&"b".repeat(32));
    let other = "a".repeat(32);
    let busy = |result| matches!(result, Err(Error::Home(home::Error::TaskBusy { .. })));
    assert!(busy(create_as(&task, &other)));
    assert_eq!(create_as(&task, &"b".repeat(32)).unwrap(), created());
    assert!(busy(create_as(&task, &other)));
}

#[test]
fn replaces_an_entry_that_is_damaged_or_names_no_task() {
    for entry in ["damaged", "no task"] {
        let task = task();
        if entry == "damaged" {
            fs::write(project_folder(&task).join("snapshot.json"), entry).unwrap();
        } else {
            reservation(&task, entry);
        }
        assert_eq!(create(&task).unwrap(), created(), "{entry}");
        assert_eq!(marker(&task).unwrap().task, "WEB-1");
    }
}

/// A claim of task `number` whose Builder was last active at `at`.
fn builds_on(task: &Fixture, number: u64, at: &str) {
    builder_runs(task, 0);
    let file = task.home.claim_file("web", 1);
    let claim = fs::read_to_string(&file).unwrap();
    fs::remove_file(file).unwrap();
    let claim = claim.replace("2026-12-05T10:00:00.000Z", at);
    fs::write(task.home.claim_file("web", number), claim).unwrap();
}

#[test]
fn replaces_no_damaged_entry_while_another_task_builds() {
    let task = task();
    let other = task.another("Second");
    let damaged = project_folder(&task).join("snapshot.json");
    fs::write(&damaged, "damaged").unwrap();

    builds_on(&task, other.code.number, "2026-12-05T10:00:00.000Z");
    let refused = refusal(create(&task));
    let Refusal::NoDiffTaskActive { active, title, .. } = refused else {
        panic!("{refused:?}");
    };
    assert_eq!((active, title.as_str()), (other.code.clone(), "Second"));
    assert_eq!(fs::read_to_string(&damaged).unwrap(), "damaged");

    // A claim of a newer version may have one.
    let claim = task.home.claim_file("web", other.code.number);
    fs::write(&claim, r#"{"schemaVersion":2}"#).unwrap();
    let refused = create(&task);
    assert!(
        matches!(&refused, Err(Error::Home(home::Error::HomeSchemaNewer { file, .. })) if *file == claim),
        "{refused:?}"
    );
    assert_eq!(fs::read_to_string(&damaged).unwrap(), "damaged");

    // A claim that is no longer held has no Build that runs.
    builds_on(&task, other.code.number, "2026-12-01T10:00:00.000Z");
    assert_eq!(create(&task).unwrap(), created());

    // Nor has a held claim whose agent has another role.
    fs::write(&damaged, "damaged").unwrap();
    builds_on(&task, other.code.number, "2026-12-05T10:00:00.000Z");
    let reviewer = fs::read_to_string(&claim)
        .unwrap()
        .replace("builder", "reviewer");
    fs::write(&claim, reviewer).unwrap();
    assert_eq!(create(&task).unwrap(), created());
}

#[test]
fn asks_for_the_build_of_another_task_only_beside_a_damaged_entry() {
    let task = task();
    let other = task.another("Second");
    builds_on(&task, other.code.number, "2026-12-05T10:00:00.000Z");
    assert_eq!(create(&task).unwrap(), created());
}

#[test]
fn does_not_take_its_own_build_for_that_of_another_task() {
    let task = task();
    fs::write(project_folder(&task).join("snapshot.json"), "damaged").unwrap();
    builder_runs(&task, 0);
    let result = create(&task);
    assert!(
        matches!(
            result,
            Err(Error::Snapshot(snapshot::Error::Invalid { .. }))
        ),
        "{result:?}"
    );
}

fn builder_history(task: &Fixture, revision: u32) {
    let run = json!({
        "ts": "2026-12-05T10:00:00.000Z", "schemaVersion": 1, "kind": "run", "run": 1,
        "role": "builder", "agent": "argani:builder", "mode": null, "paths": null,
        "scope": null, "criteria": null, "stage": "needs-build", "round": null,
        "revision": revision, "model": null, "startedAt": "2026-12-05T10:00:00.000Z",
        "session": "a".repeat(32), "endedAt": null, "durationMs": null, "tokens": null,
        "outcome": "ended", "invocationFailed": false,
    });
    let file = task.task.folder.join("history.jsonl");
    let mut history = fs::read_to_string(&file).unwrap_or_default();
    history.push_str(&format!("{run}\n"));
    fs::write(file, history).unwrap();
}

#[test]
fn reads_the_builds_of_the_history() {
    let task = task();
    builder_history(&task, 0);
    let result = create(&task);
    assert!(
        matches!(
            result,
            Err(Error::Snapshot(snapshot::Error::Invalid { .. }))
        ),
        "{result:?}"
    );
}

fn reservation_of(task: &Fixture, code: &str, work_dir: &str) {
    reservation(task, code);
    let mut found = marker(task).unwrap();
    found.work_dir = Some(work_dir.to_owned());
    found.write(&project_folder(task)).unwrap();
}

#[test]
fn deletes_no_folder_for_a_work_dir_that_the_binary_did_not_make() {
    let canaries = ["tmp/kept/a", "projects/kept", "kept"];
    for value in ["..", "../projects", "", ".", "absolute", "0123456789abcdef"] {
        for cancel in [true, false] {
            let task = task();
            let home = task.home.root().to_owned();
            for name in canaries {
                fs::create_dir_all(home.join(name)).unwrap();
            }
            let outside = root(&task).join("sub");
            fs::create_dir_all(&outside).unwrap();
            let linked = home.join("tmp/0123456789abcdef");
            std::os::unix::fs::symlink(&outside, &linked).unwrap();
            let value = match value {
                "absolute" => outside.to_string_lossy().into_owned(),
                other => other.to_owned(),
            };
            reservation_of(&task, "WEB-1", &value);
            let actions = task.actions();
            if cancel {
                actions
                    .cancel(&task.task, None, crate::actions::Via::Cli)
                    .unwrap();
            } else {
                actions.create_snapshot(&task.task, None).unwrap();
            }
            actions.after_output().unwrap();
            for name in canaries {
                assert!(home.join(name).exists(), "{value:?} {cancel}: {name}");
            }
            assert!(outside.exists(), "{value:?} {cancel}");
        }
    }
}

/// Actions on their own locks, as another process has them.
fn elsewhere<'a>(task: &'a Fixture, locks: &'a ActionLocks) -> Actions<'a> {
    Actions {
        locks,
        ..task.actions()
    }
}

/// `true` once the copy of the snapshot runs.
fn copying(task: &Fixture) -> bool {
    let work = fs::read_dir(task.home.root().join("tmp"));
    let mut folders = work.into_iter().flatten().flatten();
    marker(task).is_some_and(|marker| marker.status == Status::Reserved)
        && folders.any(|folder| folder.path().join("files").exists())
}

/// Creates the snapshot of `task`, with time that moves `step` at each look. `during` runs once,
/// while the files are copied.
fn create_while(
    task: &Fixture,
    step: Duration,
    session: Option<&str>,
    during: &dyn Fn(SystemTime),
) -> Result<SnapshotOutcome> {
    let time = Cell::new(now());
    let fired = Cell::new(false);
    let clock = || {
        time.set(time.get() + step);
        if !fired.get() && copying(task) {
            fired.set(true);
            during(time.get());
        }
        time.get()
    };
    let session = session.map(|session| SessionId::parse(session).unwrap());
    let actions = Actions {
        clock: &clock,
        ..task.actions()
    };
    let outcome = actions.create_snapshot(&task.task, session.as_ref());
    assert!(fired.get(), "the copy never looked at the clock");
    outcome
}

/// A second file, so that the copy looks at the task again after its first one.
fn more_files(task: &Fixture) {
    for name in ["b.txt", "c.txt", "d.txt"] {
        fs::write(root(task).join(name), "x".repeat(100_000)).unwrap();
    }
}

#[test]
fn keeps_the_claim_fresh_while_it_copies() {
    let task = task();
    more_files(&task);
    let session = "a".repeat(32);
    task.claim(&session);
    let seen = Cell::new(now());
    let step = Duration::from_secs(61);
    let last = || match task.home.read_claim("web", 1).unwrap() {
        ClaimFile::Present(claim) => claim.last_activity().time(),
        other => panic!("{other:?}"),
    };
    create_while(&task, step, Some(&session), &|at| seen.set(at)).unwrap();
    // The last beat is after the one of the moment the copy was watched at.
    assert!(last() > seen.get(), "{:?} {:?}", last(), seen.get());
}

#[test]
fn reports_a_task_cancelled_during_the_copy_as_closed() {
    for cleaned in [false, true] {
        let task = task();
        more_files(&task);
        let other = locks(&task.home);
        let result = create_while(&task, Duration::from_secs(2), None, &|_| {
            let actions = elsewhere(&task, &other);
            actions.cancel(&task.task, None, Via::Cli).unwrap();
            if cleaned {
                actions.after_output().unwrap();
            }
        });
        assert!(
            matches!(refusal(result), Refusal::TaskClosed { .. }),
            "{cleaned}"
        );
        assert_eq!(marker(&task), None);
    }
}

/// A task whose usable snapshot a Build has changed, revised since, with a damaged manifest.
fn to_be_recreated() -> Fixture {
    let task = task();
    create(&task).unwrap();
    builder_runs(&task, 0);
    task.put("revisions/1/revise-note.md", "x\n");
    let manifest = snapshot::snapshot_folder(&project_folder(&task)).join("manifest.json");
    fs::write(manifest, "damaged").unwrap();
    task
}

fn recreated_notices(task: &Fixture) -> usize {
    let entries = task.history().entries;
    let notices = entries.iter().filter(
        |entry| matches!(&entry.event, Event::Notice { key, .. } if key == "snapshot-recreated"),
    );
    notices.count()
}

#[test]
fn warns_again_when_a_later_build_is_left_out() {
    let task = to_be_recreated();
    create(&task).unwrap();
    builder_history(&task, 1);
    task.put("revisions/2/revise-note.md", "x\n");
    let manifest = snapshot::snapshot_folder(&project_folder(&task)).join("manifest.json");
    fs::write(manifest, "damaged").unwrap();

    assert_eq!(
        create(&task).unwrap(),
        SnapshotOutcome::Created { recreated: true }
    );

    assert_eq!(recreated_notices(&task), 2);
}

/// In a child of the test below: the creation that the crash interface stops.
#[test]
fn creates_a_snapshot_in_a_child_process() {
    in_child(|actions, task| {
        actions.create_snapshot(task, None).unwrap();
    });
}

// req: FR-BRD-021 AC 9
#[test]
fn never_loses_the_warning_of_a_recreated_snapshot() {
    let child = "actions::snapshot::tests::creates_a_snapshot_in_a_child_process";
    for operation in 1.. {
        let task = to_be_recreated();
        if finishes_in_child(&task, child, operation) {
            break;
        }
        // Whatever is ready has its warning.
        let ready = marker(&task)
            .is_some_and(|marker| marker.status == Status::Ready && marker.revision == 1);
        assert!(!ready || recreated_notices(&task) == 1, "after {operation}");
        // A snapshot that says it is ready always has its folder.
        let folder = snapshot::snapshot_folder(&project_folder(&task));
        let says_ready = marker(&task).is_some_and(|marker| marker.status == Status::Ready);
        assert!(!says_ready || folder.exists(), "after {operation}");
        create(&task).unwrap();
        assert_eq!(recreated_notices(&task), 1, "after {operation}");
    }
}

#[test]
fn reserves_nothing_when_the_ledger_cannot_be_added_to() {
    let task = task();
    let ledger = task.home.ledger_file();
    fs::write(&ledger, "").unwrap();
    fs::set_permissions(&ledger, fs::Permissions::from_mode(0o400)).unwrap();
    let before = task.tree();
    let result = create(&task);
    assert!(
        matches!(
            result,
            Err(Error::Home(home::Error::LedgerUnwritable { .. }))
        ),
        "{result:?}"
    );
    assert_eq!(marker(&task), None);
    assert!(!snapshot::snapshot_folder(&project_folder(&task)).exists());
    assert_eq!(task.tree(), before);
}

#[test]
fn starts_again_when_the_snapshot_entry_changed_before_the_reservation() {
    let task = task();
    create(&task).unwrap();
    let folder = project_folder(&task);
    let manifest = snapshot::snapshot_folder(&folder).join("manifest.json");
    let kept = fs::read(&manifest).unwrap();
    fs::remove_file(&manifest).unwrap();
    let session = "a".repeat(32);
    task.claim(&session);
    let finished = Cell::new(false);
    // Meanwhile another run of the same task finishes the snapshot.
    let clock = || {
        if !finished.replace(true) {
            fs::write(&manifest, &kept).unwrap();
            let mut entry = marker(&task).unwrap();
            entry.created_at = "2026-12-05T10:00:01.000Z".to_owned();
            entry.write(&folder).unwrap();
        }
        now()
    };
    let actions = Actions {
        clock: &clock,
        ..task.actions()
    };
    let session = SessionId::parse(&session).unwrap();
    let outcome = actions.create_snapshot(&task.task, Some(&session));
    assert_eq!(outcome.unwrap(), SnapshotOutcome::Kept);
}

// req: FR-BRD-021 AC 3
#[test]
fn deletes_what_a_stop_left_when_the_next_task_gets_its_snapshot() {
    let task = task();
    let other = task.another("Second");
    create(&task).unwrap();
    // As after a stop between the rename to `.trash-*` and the removal.
    task.actions().cancel(&task.task, None, Via::Cli).unwrap();
    assert_eq!(left_behind(&task).len(), 1);
    let actions = task.actions();
    let outcome = actions.create_snapshot(&other, None).unwrap();
    actions.after_output().unwrap();
    assert_eq!(outcome, created());
    assert_eq!(left_behind(&task), Vec::<String>::new());
    assert_eq!(marker(&task).unwrap().task, "WEB-2");
}

// req: FR-BRD-021 AC 7
#[test]
fn lets_another_task_have_the_snapshot_after_one_was_too_large() {
    let task = task();
    let other = task.another("Second");
    let large: Vec<PathBuf> = (0..11)
        .map(|number| root(&task).join(format!("large-{number}")))
        .collect();
    for file in &large {
        // Sparse: 48 MB each, together above the 500 MB limit.
        fs::File::create(file).unwrap().set_len(48_000_000).unwrap();
    }
    let result = create(&task);
    assert!(
        matches!(
            result,
            Err(Error::Snapshot(snapshot::Error::TooLarge { .. }))
        ),
        "{result:?}"
    );
    for file in &large {
        fs::remove_file(file).unwrap();
    }
    let outcome = task.actions().create_snapshot(&other, None).unwrap();
    assert_eq!(outcome, created());
}

// req: FR-BRD-021 AC 9
#[test]
fn stops_on_a_damaged_snapshot_after_the_build_until_the_task_is_revised() {
    for damaged in ["snapshot/manifest.json", "snapshot.json"] {
        let task = task();
        create(&task).unwrap();
        builder_runs(&task, 0);
        fs::remove_file(project_folder(&task).join(damaged)).unwrap();
        let before = marker(&task);
        let result = create(&task);
        assert!(
            matches!(
                result,
                Err(Error::Snapshot(snapshot::Error::Invalid { .. }))
            ),
            "{damaged}: {result:?}"
        );
        assert_eq!(marker(&task), before, "{damaged}");
        fs::remove_file(task.home.claim_file("web", 1)).unwrap();
        builder_history(&task, 0);
        task.actions()
            .revise(&task.task, Target::Spec, "again", Via::Cli)
            .unwrap();
        let actions = task.actions();
        actions.create_snapshot(&task.task, None).unwrap();
        // The old one is set aside and goes after the output.
        assert_eq!(left_behind(&task).len(), 1, "{damaged}");
        actions.after_output().unwrap();
        assert_eq!(left_behind(&task), Vec::<String>::new());
        let found = marker(&task).unwrap();
        assert_eq!((found.revision, found.status), (1, Status::Ready));
    }
}

#[test]
fn keeps_the_snapshot_as_it_is_through_a_revision() {
    let task = task();
    create(&task).unwrap();
    let folder = project_folder(&task);
    let before = crate::home::testing::tree(&folder.join("snapshot"));
    fs::write(root(&task).join("a.txt"), "changed\n").unwrap();
    task.actions()
        .revise(&task.task, Target::Spec, "again", Via::Cli)
        .unwrap();
    assert_eq!(create(&task).unwrap(), SnapshotOutcome::Kept);
    assert_eq!(crate::home::testing::tree(&folder.join("snapshot")), before);
}

// req: FR-ARC-005 AC 3, FR-BRD-021 AC 4
#[test]
fn creates_a_task_while_a_snapshot_of_the_project_is_built() {
    let task = task();
    let took = Cell::new(Duration::MAX);
    create_while(&task, Duration::from_secs(2), None, &|_| {
        // The fastest of three, so that a moment without the processor does not count.
        for request in ["Second", "Third", "Fourth"] {
            let started = Instant::now();
            task.another(request);
            took.set(took.get().min(started.elapsed()));
        }
    })
    .unwrap();
    assert!(took.get() < Duration::from_secs(1), "{:?}", took.get());
}

// req: FR-ARC-005 AC 5
#[test]
fn leaves_the_reservation_of_the_task_that_came_after_a_cancelled_one() {
    let task = task();
    more_files(&task);
    let other = task.another("Second");
    let own = locks(&task.home);
    let result = create_while(&task, Duration::from_secs(2), None, &|_| {
        let actions = elsewhere(&task, &own);
        actions.cancel(&task.task, None, Via::Cli).unwrap();
        actions.create_snapshot(&other, None).unwrap();
    });
    assert!(matches!(refusal(result), Refusal::TaskClosed { .. }));
    let found = marker(&task).unwrap();
    assert_eq!(
        (found.task.as_str(), found.status),
        ("WEB-2", Status::Ready)
    );
}

#[test]
fn keeps_no_snapshot_for_a_task_that_is_closed() {
    let task = task();
    create(&task).unwrap();
    task.put("cancel.md", "x\n");
    assert!(matches!(refusal(create(&task)), Refusal::TaskClosed { .. }));
}

#[test]
fn takes_over_its_reservation_even_with_a_build_in_the_history() {
    let task = task();
    reservation(&task, "WEB-1");
    builder_history(&task, 0);
    assert_eq!(create(&task).unwrap(), created());
}

#[test]
fn has_nothing_left_to_delete_after_a_failed_creation() {
    let task = task();
    create(&task).unwrap();
    fs::remove_file(project_folder(&task).join("snapshot/manifest.json")).unwrap();
    let secret = root(&task).join("b.txt");
    fs::write(&secret, "b\n").unwrap();
    fs::set_permissions(&secret, fs::Permissions::from_mode(0o000)).unwrap();
    let actions = task.actions();
    actions.create_snapshot(&task.task, None).unwrap_err();
    assert_eq!(left_behind(&task).len(), 1);
    actions.after_output().unwrap();
    assert_eq!(left_behind(&task), Vec::<String>::new());
    assert_eq!(
        fs::read_dir(task.home.root().join("tmp")).unwrap().count(),
        0
    );
}

#[test]
fn compares_with_the_first_snapshot_after_a_revision() {
    let task = task();
    assert_eq!(create(&task).unwrap(), created());
    fs::write(root(&task).join("a.txt"), "changed before\n").unwrap();
    task.actions()
        .revise(&task.task, Target::Spec, "note", Via::Cli)
        .unwrap();
    fs::write(root(&task).join("b.txt"), "added after\n").unwrap();
    create(&task).unwrap();

    let folder = snapshot::snapshot_folder(&project_folder(&task));
    let patch = snapshot::diff(&folder, &root(&task), &[], Duration::from_secs(60)).unwrap();
    let patch = String::from_utf8(patch).unwrap();
    assert!(patch.contains("+changed before"), "{patch}");
    assert!(patch.contains("+added after"), "{patch}");
}
