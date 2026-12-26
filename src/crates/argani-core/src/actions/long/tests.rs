use std::cell::Cell;
use std::fs::{self, File};
use std::time::{Duration, SystemTime};

use super::super::testing::{Fixture, fixture, refusal};
use super::*;
use crate::actions::{Error, Via};
use crate::home::{Event, TaskCode};
use crate::runner::{self, Invocation, Program};
use crate::snapshot::{self, Marker};
use crate::stage::tests::Folder;

fn code() -> TaskCode {
    TaskCode::parse("WEB-1").unwrap()
}

fn note(content: &str) -> Plan {
    Plan {
        writes: vec![Write::File {
            name: "notes/result.log".to_owned(),
            content: content.as_bytes().to_vec(),
        }],
        ..Plan::default()
    }
}

fn outside() -> Effects {
    Effects::Outside {
        criteria: Some(vec!["AC-1".to_owned()]),
    }
}

/// An action that changes nothing outside and writes `done`.
fn quick(fixture: &Fixture) -> Result<Stage> {
    fixture.actions().long_action(
        &fixture.task,
        "run",
        Effects::None,
        |_| Ok(()),
        |_, _| Ok(()),
        |_, ()| Ok(note("done")),
    )
}

fn work_folders(fixture: &Fixture) -> usize {
    fs::read_dir(fixture.home.root().join("tmp"))
        .unwrap()
        .count()
}

fn notices(fixture: &Fixture) -> Vec<Event> {
    let entries = fixture.history().entries.into_iter();
    entries
        .map(|entry| entry.event)
        .filter(|event| matches!(event, Event::Notice { .. }))
        .collect()
}

#[test]
fn applies_the_result_of_work_on_an_unchanged_task() {
    let fixture = fixture(Folder::spec_approved());
    let stage = fixture
        .actions()
        .long_action(
            &fixture.task,
            "run",
            outside(),
            |_| Ok(()),
            |folder, changed| {
                let output = folder.join("out");
                let invocation = Invocation {
                    program: Program::Shell("sleep 1.3; echo hello"),
                    directory: folder,
                    limit: Some(Duration::from_secs(60)),
                    stdout: &output,
                    stderr: None,
                };
                runner::run(&invocation, changed).unwrap();
                Ok(fs::read_to_string(output).unwrap())
            },
            |_, output| Ok(note(&output)),
        )
        .unwrap();
    assert_eq!(stage.name(), "needs-build");
    assert_eq!(fixture.read("notes/result.log"), "hello\n");
    assert_eq!(work_folders(&fixture), 0);
    // The marker is free again.
    quick(&fixture).unwrap();
}

#[test]
fn drops_the_result_and_records_the_command_when_the_task_is_cancelled() {
    let fixture = fixture(Folder::spec_approved());
    let stopped = Cell::new(false);
    let result = fixture.actions().long_action(
        &fixture.task,
        "run",
        outside(),
        |_| Ok(()),
        |_, changed| {
            assert!(!changed());
            fixture.actions().cancel(&fixture.task, None, Via::Cli)?;
            stopped.set(changed());
            Ok(())
        },
        |_, ()| Ok(note("done")),
    );
    assert_eq!(
        refusal(result),
        Refusal::TaskClosed {
            task: code(),
            cancelled: true
        }
    );
    assert!(stopped.get());
    assert!(!fixture.has("notes/result.log"));
    assert_eq!(
        notices(&fixture),
        [Event::Notice {
            key: "command-result-discarded".to_owned(),
            criteria: Some(vec!["AC-1".to_owned()]),
        }]
    );
    assert_eq!(work_folders(&fixture), 0);
}

#[test]
fn refuses_after_another_change_without_a_record_of_harmless_work() {
    let fixture = fixture(Folder::spec_approved());
    let result = fixture.actions().long_action(
        &fixture.task,
        "run",
        Effects::None,
        |_| Ok(()),
        |_, _| {
            fixture.put("plan.md", "changed\n");
            Ok(())
        },
        |_, ()| Ok(note("done")),
    );
    assert!(matches!(refusal(result), Refusal::NotAllowed { .. }));
    assert!(!fixture.has("notes/result.log"));
    assert_eq!(notices(&fixture), []);
}

#[test]
fn runs_the_same_action_of_a_task_only_once_at_a_time() {
    let fixture = fixture(Folder::spec_approved());
    fixture
        .actions()
        .long_action(
            &fixture.task,
            "run",
            Effects::None,
            |_| Ok(()),
            |_, _| {
                assert_eq!(
                    refusal(quick(&fixture)),
                    Refusal::ActionRunning { task: code() }
                );
                Ok(())
            },
            |_, ()| Ok(Plan::default()),
        )
        .unwrap();
}

#[test]
fn leaves_no_work_folder_after_a_refusal_or_a_failure() {
    let fixture = fixture(Folder::spec_approved());
    let refused = fixture.actions().long_action(
        &fixture.task,
        "run",
        Effects::None,
        |_| Err(Refusal::NoteMissing.into()),
        |_, _| -> Result<()> { panic!("work after a refusal") },
        |_, ()| Ok(Plan::default()),
    );
    assert_eq!(refusal(refused), Refusal::NoteMissing);
    let failed = fixture.actions().long_action(
        &fixture.task,
        "run",
        Effects::None,
        |_| Ok(()),
        |_, _| -> Result<()> { Err(Refusal::NoteMissing.into()) },
        |_, ()| Ok(Plan::default()),
    );
    assert!(matches!(failed, Err(Error::Refused(_))));
    assert_eq!(work_folders(&fixture), 0);
}

// req: FR-ARC-005 AC 6
#[test]
fn removes_only_the_old_folders_that_no_reservation_names() {
    let fixture = fixture(Folder::spec_approved());
    let folders = fixture.home.root().join("tmp");
    let aged = |name: &str, minutes: u64| {
        let folder = folders.join(name);
        fs::create_dir_all(&folder).unwrap();
        File::open(&folder)
            .unwrap()
            .set_modified(SystemTime::now() - Duration::from_secs(minutes * 60))
            .unwrap();
        folder
    };
    let old = aged("0000000000000001", 120);
    let recent = aged("0000000000000002", 10);
    let reserved = aged("0000000000000003", 120);
    let marker = Marker {
        schema_version: snapshot::SCHEMA_VERSION,
        task: "WEB-2".to_owned(),
        work_tree: "/work".into(),
        revision: 0,
        status: snapshot::Status::Reserved,
        work_dir: Some("0000000000000003".to_owned()),
        created_at: "2026-12-05T10:00:00.000Z".to_owned(),
        size_bytes: None,
        other: serde_json::Map::new(),
    };
    marker.write(&fixture.home.project_folder("web")).unwrap();
    quick(&fixture).unwrap();
    assert!(!old.exists());
    assert!(recent.exists());
    assert!(reserved.exists());
}

#[test]
fn never_applies_the_result_of_work_that_was_told_to_stop() {
    let fixture = fixture(Folder::spec_approved());
    let refused = refusal(fixture.actions().long_action(
        &fixture.task,
        "run",
        Effects::None,
        |_| Ok(()),
        |_, changed| {
            fixture.put("cancel.md", "x\n");
            assert!(changed());
            // Back as it was, after the work has already given up.
            fs::remove_file(fixture.task.folder.join("cancel.md")).unwrap();
            Ok(())
        },
        |_, ()| Ok(note("half")),
    ));
    assert!(matches!(refused, Refusal::NotAllowed { .. }), "{refused:?}");
    assert!(!fixture.has("notes/result.log"));
}

#[cfg(unix)]
#[test]
fn does_not_take_a_task_that_cannot_be_read_for_a_changed_one() {
    use std::os::unix::fs::PermissionsExt;

    let fixture = fixture(Folder::spec_approved());
    let mode = |mode| {
        let permissions = fs::Permissions::from_mode(mode);
        fs::set_permissions(&fixture.task.folder, permissions).unwrap();
    };
    fixture
        .actions()
        .long_action(
            &fixture.task,
            "run",
            Effects::None,
            |_| Ok(()),
            |_, changed| {
                mode(0o000);
                let stop = changed();
                mode(0o755);
                assert!(!stop);
                Ok(())
            },
            |_, ()| Ok(note("done")),
        )
        .unwrap();
    assert!(fixture.has("notes/result.log"));
}
