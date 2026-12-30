use std::cell::Cell;
use std::fs::{self, File};
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

use argani_platform::lock::WAIT_LIMIT;
use argani_platform::test_interface::longest_lock_wait;

use super::super::testing::{Fixture, fixture, now, refusal};
use super::*;
use crate::actions::{Error, Via};
use crate::factory::{ClaimFile, SessionId};
use crate::home::testing::{
    PROCESS_INDEX, access_log, directory, holder, locks, register, run_together, wait_for_start,
};
use crate::home::{self, ArganiHome, Event, History, NewLink, NewTask, TaskCode};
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

fn outside(criterion: &str) -> Effects {
    Effects::Outside {
        criteria: Some(vec![criterion.to_owned()]),
    }
}

fn run() -> LongAction<'static> {
    LongAction {
        name: "run",
        ..LongAction::default()
    }
}

/// An action that changes nothing outside and writes `done`.
fn quick(fixture: &Fixture) -> Result<Stage> {
    fixture.actions().long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |_| Ok(()),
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
            &run(),
            |_, _| Ok(()),
            |running| {
                running.effects = outside("AC-1");
                let folder = running.folder();
                let output = folder.join("out");
                let invocation = Invocation {
                    program: Program::Shell("sleep 1.3; echo hello"),
                    directory: folder,
                    limit: Some(Duration::from_secs(60)),
                    stdout: &output,
                    stderr: None,
                };
                runner::run(&invocation, &mut || false).unwrap();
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
    let time = Cell::new(now());
    // The task is read again once a second has passed.
    let clock = || {
        time.set(time.get() + Duration::from_secs(1));
        time.get()
    };
    let result = at_clock(&fixture, &clock).long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |running| {
            running.effects = outside("AC-1");
            assert!(!running.should_stop());
            fixture.actions().cancel(&fixture.task, None, Via::Cli)?;
            stopped.set(running.should_stop());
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
        &run(),
        |_, _| Ok(()),
        |_| {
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
            &run(),
            |_, _| Ok(()),
            |_| {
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
        &run(),
        |_, _| Err(Refusal::NoteMissing.into()),
        |_| -> Result<()> { panic!("work after a refusal") },
        |_, ()| Ok(Plan::default()),
    );
    assert_eq!(refusal(refused), Refusal::NoteMissing);
    let failed = fixture.actions().long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |_| -> Result<()> { Err(Refusal::NoteMissing.into()) },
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
        &run(),
        |_, _| Ok(()),
        |running| {
            fixture.put("cancel.md", "x\n");
            assert!(running.should_stop());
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
            &run(),
            |_, _| Ok(()),
            |running| {
                mode(0o000);
                let stop = running.should_stop();
                mode(0o755);
                assert!(!stop);
                Ok(())
            },
            |_, ()| Ok(note("done")),
        )
        .unwrap();
    assert!(fixture.has("notes/result.log"));
}

const SESSION: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// Actions whose time the test moves.
fn at_clock<'a>(fixture: &'a Fixture, clock: &'a dyn Fn() -> SystemTime) -> Actions<'a> {
    Actions {
        clock,
        ..fixture.actions()
    }
}

fn last_activity(fixture: &Fixture) -> SystemTime {
    match fixture.home.read_claim("web", 1).unwrap() {
        ClaimFile::Present(claim) => claim.last_activity().time(),
        other => panic!("{other:?}"),
    }
}

fn modified(folder: &Path) -> SystemTime {
    fs::metadata(folder).unwrap().modified().unwrap()
}

// req: FR-ARC-005 AC 7
#[test]
fn keeps_the_claim_and_the_work_folder_fresh_during_long_work() {
    let fixture = fixture(Folder::spec_approved());
    fixture.claim(SESSION);
    let session = SessionId::parse(SESSION).unwrap();
    let time = Cell::new(now());
    let clock = || time.get();
    let actions = at_clock(&fixture, &clock);
    let action = LongAction {
        session: Some(&session),
        ..run()
    };
    actions
        .long_action(
            &fixture.task,
            &action,
            |_, _| Ok(()),
            |running| {
                let long_ago = SystemTime::now() - Duration::from_secs(600);
                for second in 1..=130 {
                    time.set(now() + Duration::from_secs(second));
                    if second % 60 == 0 {
                        let folder = File::open(running.folder()).unwrap();
                        folder.set_modified(long_ago).unwrap();
                        assert!(!running.should_stop());
                        assert_eq!(last_activity(&fixture), time.get());
                        assert!(modified(running.folder()) > long_ago);
                    }
                }
                // Another session takes over: its claim is left alone, the work goes on.
                fixture.claim(&"b".repeat(32));
                time.set(now() + Duration::from_secs(200));
                assert!(!running.should_stop());
                assert_eq!(last_activity(&fixture), now());
                Ok(())
            },
            |_, ()| Ok(note("done")),
        )
        .unwrap();
    // The claim is not checked again when the result is applied.
    assert!(fixture.has("notes/result.log"));
}

#[test]
fn refuses_a_session_that_another_one_holds_the_task_against() {
    let fixture = fixture(Folder::spec_approved());
    fixture.claim(&"b".repeat(32));
    let session = SessionId::parse(SESSION).unwrap();
    let action = LongAction {
        session: Some(&session),
        ..run()
    };
    let result = fixture.actions().long_action(
        &fixture.task,
        &action,
        |_, _| Ok(()),
        |_| -> Result<()> { panic!("work after a refusal") },
        |_, ()| Ok(Plan::default()),
    );
    assert!(
        matches!(result, Err(Error::Home(home::Error::TaskBusy { .. }))),
        "{result:?}"
    );
}

#[test]
fn keeps_every_old_work_folder_while_a_snapshot_of_a_newer_version_may_need_one() {
    let fixture = fixture(Folder::spec_approved());
    let old = fixture.home.root().join(WORK_FOLDERS).join("old");
    fs::create_dir_all(&old).unwrap();
    let two_hours_ago = SystemTime::now() - Duration::from_secs(7_200);
    let age = || {
        File::open(&old)
            .unwrap()
            .set_modified(two_hours_ago)
            .unwrap()
    };
    age();
    let marker = fixture.home.project_folder("web").join("snapshot.json");
    fs::write(&marker, r#"{"schemaVersion":2}"#).unwrap();

    fixture.actions().work_folder().unwrap();
    assert!(old.exists());

    fs::remove_file(&marker).unwrap();
    age();
    fixture.actions().work_folder().unwrap();
    assert!(!old.exists());
}

// req: FR-ARC-005 AC 8
#[test]
fn records_nothing_when_the_work_folder_was_taken_as_stale() {
    let fixture = fixture(Folder::spec_approved());
    let before = fixture.artifacts();
    let result = fixture.actions().long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |running| {
            fs::remove_dir_all(running.folder()).unwrap();
            let part = running.apply_part("AC-1", |_| Ok(note("part")));
            assert!(
                matches!(part, Err(Error::Home(home::Error::Io { .. }))),
                "{part:?}"
            );
            Ok(())
        },
        |_, ()| Ok(note("done")),
    );
    assert!(
        matches!(result, Err(Error::Home(home::Error::Io { .. }))),
        "{result:?}"
    );
    assert_eq!(fixture.artifacts(), before);
}

#[test]
fn ignores_the_time_limit_notes_and_the_file_that_others_write_meanwhile() {
    let fixture = fixture(Folder::built(&[]));
    let action = LongAction {
        ignored: Some("review/round-1/review-code.md".to_owned()),
        ..run()
    };
    fixture
        .actions()
        .long_action(
            &fixture.task,
            &action,
            |_, _| Ok(()),
            |running| {
                fixture.put("time-limit.md", "x\n");
                fixture.put("review/round-1/review-code.md", "x\n");
                fixture.put("notes/other.log", "x\n");
                assert!(!running.should_stop());
                Ok(())
            },
            |_, ()| Ok(note("done")),
        )
        .unwrap();
    assert!(fixture.has("notes/result.log"));
}

#[test]
fn reports_a_failure_of_work_on_a_cancelled_task_as_closed() {
    let fixture = fixture(Folder::spec_approved());
    let result = fixture.actions().long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |running| -> Result<()> {
            running.effects = outside("AC-1");
            fixture.actions().cancel(&fixture.task, None, Via::Cli)?;
            Err(Refusal::NoteMissing.into())
        },
        |_, ()| Ok(Plan::default()),
    );
    assert!(matches!(refusal(result), Refusal::TaskClosed { .. }));
    assert_eq!(notices(&fixture).len(), 1);
}

fn part(name: &str) -> Plan {
    Plan {
        writes: vec![Write::File {
            name: format!("{name}.log"),
            content: name.as_bytes().to_vec(),
        }],
        ..Plan::default()
    }
}

#[test]
fn records_each_part_and_only_discards_what_was_not_recorded() {
    let fixture = fixture(Folder::spec_approved());
    let result = fixture.actions().long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |running| {
            running.effects = outside("AC-1");
            running.apply_part("AC-1", |_| Ok(part("first")))?;
            // What the action wrote itself is not a change.
            assert!(!running.should_stop());
            running.effects = outside("AC-2");
            fixture.actions().cancel(&fixture.task, None, Via::Cli)?;
            running.apply_part("AC-2", |_| Ok(part("second")))?;
            panic!("work goes on after a refusal")
        },
        |_, ()| -> Result<Plan> { panic!("applied after a refusal") },
    );
    assert!(matches!(refusal(result), Refusal::TaskClosed { .. }));
    assert!(fixture.has("first.log"));
    assert!(!fixture.has("second.log"));
    assert_eq!(
        notices(&fixture),
        [Event::Notice {
            key: "command-result-discarded".to_owned(),
            criteria: Some(vec!["AC-2".to_owned()]),
        }]
    );
}

#[test]
fn waits_a_minute_for_the_task_lock_before_it_gives_a_part_up() {
    let fixture = fixture(Folder::spec_approved());
    let locks = locks(&fixture.home).with_wait_limit(Duration::from_millis(1));
    let time = Cell::new(now());
    // Each look at the clock is 25 seconds later than the one before.
    let clock = || {
        time.set(time.get() + Duration::from_secs(25));
        time.get()
    };
    let actions = Actions {
        locks: &locks,
        ..at_clock(&fixture, &clock)
    };
    let other = crate::home::testing::locks(&fixture.home);
    let result = actions.long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |running| {
            running.effects = outside("AC-1");
            let lock = Lock::Task {
                project: "web".to_owned(),
                number: 1,
            };
            let _held = other.acquire(&lock, &holder()).unwrap();
            running.apply_part("AC-1", |_| Ok(part("first")))
        },
        |_, ()| Ok(Plan::default()),
    );
    assert_eq!(
        refusal(result),
        Refusal::AcceptanceResultUnrecorded {
            task: code(),
            criterion: "AC-1".to_owned(),
            seconds: 60,
        }
    );
    assert!(!fixture.has("first.log"));
    assert_eq!(notices(&fixture), []);
}

#[test]
fn records_the_parts_once_after_the_task_lock_was_busy_for_half_a_minute() {
    let fixture = fixture(Folder::spec_approved());
    let locks = locks(&fixture.home).with_wait_limit(Duration::from_millis(1));
    let other = crate::home::testing::locks(&fixture.home);
    let held = std::cell::RefCell::new(None);
    let taken = Cell::new(now());
    let time = Cell::new(now());
    // Each look at the clock is 10 seconds later; the other holder lets go after 30.
    let clock = || {
        time.set(time.get() + Duration::from_secs(10));
        if time.get() >= taken.get() + Duration::from_secs(30) {
            held.borrow_mut().take();
        }
        time.get()
    };
    let actions = Actions {
        locks: &locks,
        ..at_clock(&fixture, &clock)
    };
    let record = |name: &str| Plan {
        writes: vec![Write::Event(Event::Notice {
            key: name.to_owned(),
            criteria: None,
        })],
        ..Plan::default()
    };
    actions
        .long_action(
            &fixture.task,
            &run(),
            |_, _| Ok(()),
            |running| {
                let lock = Lock::Task {
                    project: "web".to_owned(),
                    number: 1,
                };
                taken.set(time.get());
                *held.borrow_mut() = Some(other.acquire(&lock, &holder()).unwrap());
                running.apply_part("AC-1", |_| Ok(record("first")))?;
                assert!(time.get() >= taken.get() + Duration::from_secs(30));
                running.apply_part("AC-2", |_| Ok(record("second")))
            },
            |_, ()| Ok(Plan::default()),
        )
        .unwrap();
    let recorded = ["first", "second"].map(|key| Event::Notice {
        key: key.to_owned(),
        criteria: None,
    });
    assert_eq!(notices(&fixture), recorded);
}

#[cfg(unix)]
#[test]
fn stops_a_running_command_and_its_children_soon_after_a_cancellation() {
    let fixture = fixture(Folder::spec_approved());
    let result = at_clock(&fixture, &SystemTime::now).long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |running| {
            let folder = running.folder().to_owned();
            // The child keeps the group alive unless the whole group is stopped.
            let invocation = Invocation {
                program: Program::Shell("sleep 60 & sleep 60; wait"),
                directory: &folder,
                limit: Some(Duration::from_secs(120)),
                stdout: &folder.join("out"),
                stderr: None,
            };
            let mut cancelled = None;
            let outcome = runner::run(&invocation, &mut || {
                let stop = running.should_stop();
                cancelled.get_or_insert_with(|| {
                    let actions = fixture.actions();
                    actions.cancel(&fixture.task, None, Via::Cli).unwrap();
                    Instant::now()
                });
                stop
            })
            .unwrap();
            assert_eq!(outcome.ending, runner::Ending::Stopped);
            let waited = cancelled.unwrap().elapsed();
            assert!(waited < Duration::from_secs(3), "{waited:?}");
            Ok(())
        },
        |_, ()| Ok(note("done")),
    );
    assert!(matches!(refusal(result), Refusal::TaskClosed { .. }));
    assert!(!fixture.has("notes/result.log"));
}

#[test]
fn reports_nothing_that_is_recorded_as_discarded() {
    let fixture = fixture(Folder::spec_approved());
    let result = fixture.actions().long_action(
        &fixture.task,
        &run(),
        |_, _| Ok(()),
        |running| {
            running.effects = outside("AC-1");
            running.apply_part("AC-1", |_| Ok(part("first")))?;
            fixture.actions().cancel(&fixture.task, None, Via::Cli)?;
            Ok(())
        },
        |_, ()| Ok(Plan::default()),
    );
    assert!(matches!(refusal(result), Refusal::TaskClosed { .. }));
    assert_eq!(notices(&fixture), []);
}

/// The long actions of the load of NFR-ARC-002, whose commands the binary cannot run yet: eight
/// processes, on four tasks of two projects, run commands of 1 to 5 seconds beside short writes.
/// For the nightly suite.
#[test]
#[ignore = "runs commands for seconds on the real clock"]
fn holds_no_lock_while_long_commands_of_eight_processes_run() {
    const HOME: &str = "ARGANI_CORE_TEST_LONG_HOME";
    const ROUNDS: usize = 8;
    const TASKS: [&str; 4] = ["WEB-1", "WEB-2", "API-1", "API-2"];
    if let Some(root) = std::env::var_os(HOME) {
        // One of the eight processes.
        let home = ArganiHome::locate(Some(&root), None).unwrap();
        let process: usize = std::env::var(PROCESS_INDEX).unwrap().parse().unwrap();
        // A lock that is held for as long as a command runs would be waited for. With the wait limit
        // of the product, a request that does not get its lock in time fails the test.
        let locks = locks(&home);
        let holder = holder();
        let actions = Actions {
            home: &home,
            locks: &locks,
            holder: &holder,
            clock: &SystemTime::now,
            pending: Default::default(),
        };
        let name = format!("run-{process}");
        let action = LongAction {
            name: &name,
            ..LongAction::default()
        };
        let note = |file: String| Plan {
            writes: vec![Write::File {
                name: format!("notes/{file}"),
                content: b"done".to_vec(),
            }],
            ..Plan::default()
        };
        wait_for_start(&home);
        for round in 0..ROUNDS {
            let task = home.find_task(TASKS[(process + round) % 4], None).unwrap();
            let command = format!("sleep {}", 1 + (process + round) % 5);
            actions
                .long_action(
                    &task,
                    &action,
                    |_, _| Ok(()),
                    |running| {
                        let folder = running.folder().to_owned();
                        let invocation = Invocation {
                            program: Program::Shell(&command),
                            directory: &folder,
                            limit: Some(Duration::from_secs(600)),
                            stdout: &folder.join("out"),
                            stderr: None,
                        };
                        runner::run(&invocation, &mut || running.should_stop()).unwrap();
                        Ok(())
                    },
                    |_, ()| Ok(note(format!("long-{process}-{round}"))),
                )
                .unwrap();
            let other = home
                .find_task(TASKS[(process + round + 1) % 4], None)
                .unwrap();
            let short = |_: &Current| Ok(note(format!("short-{process}-{round}")));
            actions.write_task(&other, short).unwrap();
        }
        return;
    }
    let fixture = fixture(Folder::spec_approved());
    fixture.another("Second");
    let home = &fixture.home;
    let api = directory(home.root().parent().unwrap(), "api");
    register(home, "api", "API", &api, serde_json::json!({})).unwrap();
    for request in ["First", "Second"] {
        let holder = holder();
        let locks = locks(home);
        let tasks = home.lock_tasks(&locks, &holder, "api").unwrap();
        let new = NewTask {
            request,
            working_directory: &api,
            project_root: &api,
            link: NewLink::None,
        };
        tasks.prepare(&new).unwrap().publish().unwrap();
    }

    run_together("holds_no_lock_while_long_commands", HOME, home, 8);

    let longest = longest_lock_wait(&access_log(home)).unwrap();
    println!("longest wait for a lock: {longest:?}");
    assert!(
        longest <= WAIT_LIMIT + Duration::from_secs(1),
        "{longest:?}"
    );

    let mut notes = 0;
    for code in TASKS {
        let task = home.find_task(code, None).unwrap();
        notes += fs::read_dir(task.folder.join("notes")).unwrap().count();
        assert_eq!(History::read(&task.folder).unwrap().skipped_lines, 0);
    }
    assert_eq!(notes, 8 * ROUNDS * 2);
    assert_eq!(work_folders(&fixture), 0);
}
