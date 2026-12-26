use std::fs;
use std::os::unix::fs::PermissionsExt;

use argani_platform::lock::{ActionLocks, Lock, LockGuard};
use serde_json::json;

use super::*;
use crate::home::testing::{
    directory, holder, home, locks, patient_locks, register, run_together, wait_for_start,
};

fn web() -> (tempfile::TempDir, ArganiHome) {
    let (folder, home) = home();
    let directory = directory(folder.path(), "web");
    register(&home, "web", "WEB", &directory, json!({})).unwrap();
    (folder, home)
}

fn lock<'run>(locks: &'run ActionLocks, lock: &Lock) -> LockGuard<'run> {
    locks.acquire(lock, &holder()).unwrap()
}

fn task_lock(locks: &ActionLocks) -> LockGuard<'_> {
    let task = Lock::Task {
        project: "web".to_owned(),
        number: 12,
    };
    lock(locks, &task)
}

fn project_lock(locks: &ActionLocks) -> LockGuard<'_> {
    let project = Lock::Project {
        project: "web".to_owned(),
    };
    lock(locks, &project)
}

fn summary(code: &str, column: &str) -> TaskSummary {
    TaskSummary {
        code: code.to_owned(),
        project: "web".to_owned(),
        title: "Add a contact page".to_owned(),
        column: column.to_owned(),
        created_at: "2026-12-04T09:00:00.100Z".to_owned(),
        done_at: None,
        cancelled: false,
        continues: Some(Continuation {
            code: "WEB-3".to_owned(),
            kind: LinkKind::FollowUp,
        }),
    }
}

fn lines(home: &ArganiHome) -> Vec<String> {
    let text = fs::read_to_string(home.ledger_file()).unwrap();
    text.lines().map(str::to_owned).collect()
}

/// A line without its time.
fn body(line: &str) -> &str {
    &line[line.find("\"schemaVersion\"").unwrap()..]
}

#[test]
fn writes_every_kind_of_entry_in_one_line_each() -> Result<()> {
    let (_folder, home) = web();
    let held = locks(&home);
    record_task_number(&home, "2026-12-04T09:00:00.050Z", "WEB", "web", 12)?;
    {
        let guard = task_lock(&held);
        assert!(record_task_summary(
            &home,
            &summary("WEB-12", "Intake"),
            &guard
        )?);
    }
    {
        let guard = project_lock(&held);
        record_missing(&home, &home.project("web").unwrap(), &read(&home)?, &guard)?;
    }
    let registry = lock(&held, &Lock::Registry);
    let counts = BTreeMap::from([("command".to_owned(), 3)]);
    assert!(record_events_summary(
        &home,
        "2026-09-01",
        counts,
        &registry
    )?);
    record_events_cleanup(&home, "2026-12-04", 1, &registry)?;

    let found = lines(&home);
    assert_eq!(
        found[0],
        "{\"ts\":\"2026-12-04T09:00:00.050Z\",\"schemaVersion\":1,\"kind\":\"task-number\",\
         \"prefix\":\"WEB\",\"project\":\"web\",\"number\":12}"
    );
    let bodies: Vec<_> = found[1..].iter().map(|line| body(line)).collect();
    assert_eq!(
        bodies,
        [
            "\"schemaVersion\":1,\"kind\":\"task-summary\",\"code\":\"WEB-12\",\
             \"project\":\"web\",\"title\":\"Add a contact page\",\"column\":\"Intake\",\
             \"createdAt\":\"2026-12-04T09:00:00.100Z\",\"doneAt\":null,\"cancelled\":false,\
             \"continues\":{\"code\":\"WEB-3\",\"kind\":\"follow-up\"}}",
            "\"schemaVersion\":1,\"kind\":\"task-missing\",\"code\":\"WEB-12\",\"project\":\"web\"}",
            "\"schemaVersion\":1,\"kind\":\"events-summary\",\"date\":\"2026-09-01\",\
             \"month\":\"2026-09\",\"counts\":{\"command\":3}}",
            "\"schemaVersion\":1,\"kind\":\"events-cleanup\",\"date\":\"2026-12-04\",\"deleted\":1}",
        ]
    );
    let ledger = read(&home)?;
    assert_eq!(ledger.entries.len(), 5);
    assert_eq!(ledger.skipped_lines, 0);
    Ok(())
}

#[test]
fn adds_a_summary_only_when_it_differs_or_the_task_was_missing() -> Result<()> {
    let (_folder, home) = web();
    let held = locks(&home);
    let written = |column: &str| {
        let guard = task_lock(&held);
        record_task_summary(&home, &summary("WEB-12", column), &guard)
    };

    assert!(written("Intake")?);
    assert!(!written("Intake")?);
    assert!(written("Done")?);
    {
        let guard = project_lock(&held);
        record_missing(&home, &home.project("web").unwrap(), &read(&home)?, &guard)?;
        record_missing(&home, &home.project("web").unwrap(), &read(&home)?, &guard)?;
    }
    assert_eq!(lines(&home).len(), 3);
    assert!(written("Done")?);
    assert!(!written("Done")?);
    Ok(())
}

#[test]
fn marks_only_seen_tasks_of_the_project_whose_folder_is_gone() -> Result<()> {
    let (_folder, home) = web();
    let held = locks(&home);
    fs::create_dir_all(home.tasks_folder("web").join("02-kept")).unwrap();
    record_task_number(&home, "t", "WEB", "web", 9)?;
    let mut other = summary("API-1", "Done");
    other.project = "api".to_owned();
    for task in [
        summary("WEB-2", "Done"),
        summary("WEB-5", "Done"),
        summary("not a code", "Done"),
        other,
    ] {
        let of_its_project = Lock::Task {
            project: task.project.clone(),
            number: 1,
        };
        record_task_summary(&home, &task, &lock(&held, &of_its_project))?;
    }

    let guard = project_lock(&held);
    record_missing(&home, &home.project("web").unwrap(), &read(&home)?, &guard)?;

    let missing: Vec<_> = read(&home)?
        .entries
        .into_iter()
        .filter(|entry| matches!(entry, Entry::TaskMissing { .. }))
        .collect();
    assert_eq!(
        missing,
        [Entry::TaskMissing {
            code: "WEB-5".to_owned(),
            project: "web".to_owned()
        }]
    );
    Ok(())
}

#[test]
fn skips_and_counts_damaged_unknown_and_newer_lines() -> Result<()> {
    let (_folder, home) = web();
    let number = "\"kind\":\"task-number\",\"prefix\":\"WEB\",\"project\":\"web\",\"number\":";
    let mut content = Vec::new();
    for line in [
        format!("{{{number}1}}"),
        String::new(),
        "{\"cut".to_owned(),
        "[\"task-number\",\"WEB\",\"web\",2]".to_owned(),
        "{\"kind\":\"rumour\"}".to_owned(),
        "{\"kind\":\"task-number\",\"prefix\":\"WEB\"}".to_owned(),
        "{\"schemaVersion\":2,\"kind\":\"events-cleanup\",\"date\":\"d\",\"deleted\":0}".to_owned(),
        // A number of a newer version still counts, so that it is never used twice.
        format!("{{\"schemaVersion\":2,{number}7,\"more\":true}}"),
    ] {
        content.extend(line.bytes());
        content.push(b'\n');
    }
    content.extend(b"\xff\xfe\n{\"cut off");
    fs::write(home.ledger_file(), &content).unwrap();

    let ledger = read(&home)?;

    let numbers: Vec<_> = ledger.task_numbers().map(|(.., number)| number).collect();
    assert_eq!(numbers, [1, 7]);
    assert_eq!(ledger.entries.len(), 2);
    assert_eq!(ledger.skipped_lines, 8);
    assert_eq!(fs::read(home.ledger_file()).unwrap(), content);
    Ok(())
}

#[test]
fn reads_a_missing_or_empty_ledger_as_empty() -> Result<()> {
    let (_folder, home) = web();

    for _ in 0..2 {
        let ledger = read(&home)?;
        assert_eq!((ledger.entries.len(), ledger.skipped_lines), (0, 0));
        fs::write(home.ledger_file(), "").unwrap();
    }
    Ok(())
}

#[test]
fn says_whether_the_ledger_can_be_appended_and_read() {
    let (_folder, home) = web();
    ensure_writable(&home).unwrap();
    record_task_number(&home, "t", "WEB", "web", 1).unwrap();
    let mode = |mode| {
        fs::set_permissions(home.ledger_file(), fs::Permissions::from_mode(mode)).unwrap();
    };

    mode(0o400);
    for outcome in [
        ensure_writable(&home),
        record_task_number(&home, "t", "WEB", "web", 2),
    ] {
        assert!(matches!(outcome, Err(Error::LedgerUnwritable { .. })));
    }
    mode(0o000);
    assert!(matches!(read(&home), Err(Error::Io { .. })));
    mode(0o600);
}

#[test]
fn reports_every_writer_that_cannot_append() {
    let (_folder, home) = web();
    let held = locks(&home);
    record_task_summary(&home, &summary("WEB-1", "Intake"), &task_lock(&held)).unwrap();
    fs::set_permissions(home.ledger_file(), fs::Permissions::from_mode(0o400)).unwrap();
    let ledger = read(&home).unwrap();

    let done = record_task_summary(&home, &summary("WEB-1", "Done"), &task_lock(&held));
    let project = home.project("web").unwrap();
    let marked = record_missing(&home, &project, &ledger, &project_lock(&held));
    let registry = lock(&held, &Lock::Registry);
    let failures = [
        done.map(drop),
        marked,
        record_events_summary(&home, "2026-09-01", BTreeMap::new(), &registry).map(drop),
        record_events_cleanup(&home, "2026-12-04", 0, &registry),
    ];

    for failure in failures {
        assert!(matches!(failure, Err(Error::LedgerUnwritable { .. })));
    }
    // The next task cannot be created either: its missing mark cannot be recorded.
    drop(registry);
    let tasks = home.lock_tasks(&held, &holder(), "web").unwrap();
    let new = crate::home::NewTask {
        request: "a",
        working_directory: home.root(),
        project_root: home.root(),
        link: crate::home::NewLink::None,
    };
    assert!(matches!(
        tasks.prepare(&new).map(drop),
        Err(Error::LedgerUnwritable { .. })
    ));
}

#[test]
fn reports_a_task_folder_list_that_cannot_be_read() {
    let (_folder, home) = web();
    let tasks = home.tasks_folder("web");
    fs::create_dir_all(&tasks).unwrap();
    fs::set_permissions(&tasks, fs::Permissions::from_mode(0o000)).unwrap();
    let held = locks(&home);
    let guard = project_lock(&held);

    let marked = record_missing(
        &home,
        &home.project("web").unwrap(),
        &Ledger::default(),
        &guard,
    );

    assert!(matches!(marked, Err(Error::Io { .. })));
    fs::set_permissions(&tasks, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn reports_a_summary_or_marker_that_cannot_use_the_ledger() {
    let (_folder, home) = web();
    fs::create_dir(home.ledger_file()).unwrap();
    let held = locks(&home);

    assert!(matches!(
        record_task_summary(&home, &summary("WEB-1", "Done"), &task_lock(&held)),
        Err(Error::Io { .. })
    ));
    let registry = lock(&held, &Lock::Registry);
    let summarised = record_events_summary(&home, "2026-09-01", BTreeMap::new(), &registry);
    assert!(matches!(summarised, Err(Error::Io { .. })));
}

/// Eight processes summarise the same event log files at once under the registry lock: each file
/// gets exactly one entry (FR-BRD-016).
#[test]
fn summarises_each_event_file_once_across_processes() {
    const HOME: &str = "ARGANI_CORE_TEST_LEDGER_HOME";
    const DATES: u32 = 28;
    let date = |day| format!("2026-09-{day:02}");
    if let Some(root) = std::env::var_os(HOME) {
        let home = ArganiHome::locate(Some(&root), None).unwrap();
        wait_for_start(&home);
        let held = patient_locks(&home);
        for day in 1..=DATES {
            let registry = lock(&held, &Lock::Registry);
            record_events_summary(&home, &date(day), BTreeMap::new(), &registry).unwrap();
        }
        return;
    }
    let (_folder, home) = web();

    run_together("summarises_each_event_file_once", HOME, &home, 8);

    assert_eq!(lines(&home).len(), DATES as usize);
}

#[test]
fn keeps_only_the_number_of_a_line_whose_project_name_is_not_one() -> Result<()> {
    let (_folder, home) = web();
    let lines = concat!(
        "{\"kind\":\"task-number\",\"prefix\":\"WEB\",\"project\":\"../x\",\"number\":1}\n",
        "{\"kind\":\"task-missing\",\"code\":\"WEB-1\",\"project\":\"/etc\"}\n",
        "{\"kind\":\"events-cleanup\",\"date\":\"2026-12-04\",\"deleted\":0}\n",
    );
    fs::write(home.ledger_file(), lines).unwrap();

    let ledger = read(&home)?;

    // The number stays taken, or a new task would get it again.
    let numbers: Vec<_> = ledger.task_numbers().map(|(.., number)| number).collect();
    assert_eq!(numbers, [1]);
    assert_eq!((ledger.entries.len(), ledger.skipped_lines), (2, 1));
    assert_eq!(ledger.bytes, lines.len() as u64);
    Ok(())
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "task lock")]
fn refuses_a_writer_that_holds_another_lock() {
    let (_folder, home) = web();
    let held = locks(&home);
    let _ = record_task_summary(&home, &summary("WEB-1", "Done"), &project_lock(&held));
}
