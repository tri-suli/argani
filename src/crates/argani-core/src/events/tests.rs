use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argani_platform::lock::{ActionLocks, Lock, LockGuard};
use serde_json::{Map, Value, json};

use super::*;
use crate::home::testing::{holder, home, locks, run_together, tree, wait_for_start};
use crate::home::{ArganiHome, Error};

const DAY: u64 = 86_400;

/// 2026-12-05T10:00:00Z.
fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_796_464_800)
}

fn days_ago(days: u64) -> String {
    Timestamp::from(now() - Duration::from_secs(days * DAY)).date()
}

fn ready() -> (tempfile::TempDir, ArganiHome) {
    let (folder, home) = home();
    home.ensure().unwrap();
    (folder, home)
}

fn registry_lock(locks: &ActionLocks) -> LockGuard<'_> {
    locks.acquire(&Lock::Registry, &holder()).unwrap()
}

fn envelope(event: &str) -> Envelope<'_> {
    Envelope {
        event,
        source: Source::Hook,
        session: Some("b81e"),
        project: Some("web"),
        task: Some("WEB-12"),
    }
}

fn fields(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap()
}

fn file(home: &ArganiHome, date: &str) -> std::path::PathBuf {
    home.root().join("events").join(format!("{date}.jsonl"))
}

fn lines(home: &ArganiHome) -> Vec<String> {
    let text = fs::read_to_string(file(home, &days_ago(0))).unwrap();
    text.lines().map(str::to_owned).collect()
}

#[test]
fn writes_the_envelope_and_the_fields_to_the_file_of_the_utc_date() {
    let (_folder, home) = ready();
    let extra = json!({"run": 7, "event": "other", "source": "other"});

    assert!(
        home.write_event(now(), &envelope("agent-stop"), fields(extra))
            .unwrap()
    );
    let bare = Envelope {
        event: "hook-error",
        source: Source::Binary,
        session: None,
        project: None,
        task: None,
    };
    let own = json!({"session": "x", "project": "y", "task": "z"});
    assert!(home.write_event(now(), &bare, fields(own)).unwrap());

    let lines: Vec<Value> = lines(&home)
        .iter()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(
        lines,
        [
            json!({"ts": "2026-12-05T10:00:00.000Z", "schemaVersion": 1, "event": "agent-stop",
                   "source": "hook", "session": "b81e", "project": "web", "task": "WEB-12", "run": 7}),
            json!({"ts": "2026-12-05T10:00:00.000Z", "schemaVersion": 1, "event": "hook-error",
                   "source": "binary"}),
        ]
    );
}

#[test]
fn records_a_command_without_its_output_and_with_a_short_text() {
    let (_folder, home) = ready();
    let mut run = CommandRun {
        command: "git diff".to_owned(),
        cwd: "/w".to_owned(),
        purpose: Purpose::Diff,
        exit_code: Some(0),
        timed_out: false,
        duration_ms: 84,
    };
    home.write_command_event(now(), Some("b81e"), Some("web"), None, &run)
        .unwrap();
    run.command = "é".repeat(1025);
    run.exit_code = None;
    home.write_command_event(now(), None, None, None, &run)
        .unwrap();

    let lines = lines(&home);
    let short: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(
        short,
        json!({"ts": "2026-12-05T10:00:00.000Z", "schemaVersion": 1, "event": "command",
               "source": "binary", "session": "b81e", "project": "web", "command": "git diff",
               "cwd": "/w", "purpose": "diff", "exitCode": 0, "timedOut": false, "durationMs": 84})
    );
    let long: Value = serde_json::from_str(&lines[1]).unwrap();
    assert_eq!(long["command"], json!("é".repeat(1024)));
    assert_eq!(long["truncated"], json!(true));
    assert_eq!(long["exitCode"], Value::Null);
}

#[test]
fn shortens_text_fields_to_keep_a_line_within_the_limit() {
    let (_folder, home) = ready();
    let long = "é\"".repeat(3000);
    let extra = json!({"path": long, "error": long, "run": 1});

    home.write_event(now(), &envelope("write-denied"), fields(extra))
        .unwrap();
    let many: Vec<u64> = (0..2000).collect();
    let extra = json!({"criteria": many, "note": ""});
    home.write_event(now(), &envelope(&"x".repeat(200)), fields(extra))
        .unwrap();

    let lines = lines(&home);
    assert!(lines.iter().all(|line| line.len() < MAXIMUM_LINE));
    let shortened: Value = serde_json::from_str(&lines[0]).unwrap();
    assert_eq!(shortened["truncated"], json!(true));
    assert_eq!(shortened["run"], json!(1));
    assert!(long.starts_with(shortened["path"].as_str().unwrap()));
    let dropped: Value = serde_json::from_str(&lines[1]).unwrap();
    assert_eq!(
        dropped,
        json!({"ts": "2026-12-05T10:00:00.000Z", "schemaVersion": 1, "event": "dropped",
               "source": "hook", "droppedEvent": "x".repeat(100)})
    );
}

// req: FR-BRD-016 AC 1
#[test]
fn keeps_every_line_of_eight_processes_that_write_at_once() {
    const HOME: &str = "ARGANI_CORE_TEST_EVENTS_HOME";
    const EACH: usize = 10_000;
    if let Some(root) = std::env::var_os(HOME) {
        let home = ArganiHome::locate(Some(&root), None).unwrap();
        let extra = fields(json!({"text": "x".repeat(200), "writer": std::process::id()}));
        wait_for_start(&home);
        for _ in 0..EACH {
            assert!(
                home.write_event(now(), &envelope("agent-start"), extra.clone())
                    .unwrap()
            );
        }
        return;
    }
    let (_folder, home) = ready();

    run_together("keeps_every_line_of_eight_processes", HOME, &home, 8);

    let (events, skipped) = home.read_events(&days_ago(0)).unwrap();
    assert_eq!((events.len(), skipped), (8 * EACH, 0));
}

#[test]
fn reads_past_a_cut_off_line_and_lines_that_are_not_events() {
    let (_folder, home) = ready();
    home.write_event(now(), &envelope("agent-start"), Map::new())
        .unwrap();
    OpenOptions::new()
        .append(true)
        .open(file(&home, &days_ago(0)))
        .unwrap()
        .write_all(b"\n{\"event\":\"no-time\"}\n\xff\n{\"ts\":\"2026")
        .unwrap();
    for _ in 0..2 {
        home.write_event(now(), &envelope("agent-stop"), Map::new())
            .unwrap();
    }

    let (events, skipped) = home.read_events(&days_ago(0)).unwrap();

    let names: Vec<_> = events.iter().map(|event| event.event.as_str()).collect();
    assert_eq!(names, ["agent-start", "agent-stop", "agent-stop"]);
    assert_eq!(skipped, 3);
    assert_eq!(home.read_events("2000-01-01").unwrap().0.len(), 0);
}

#[test]
fn reads_the_days_from_a_time_to_now_even_when_the_clock_went_back() {
    let (_folder, home) = ready();
    let day = Duration::from_secs(DAY);
    for days in [3, 2, 0] {
        let time = now() - day * days;
        home.write_event(time, &envelope("agent-start"), Map::new())
            .unwrap();
    }

    let count = |from, to| home.events_between(from, to).0.len();

    assert_eq!(count(now() - day * 2, now()), 2);
    assert_eq!(count(now() - day * 3, now() - day * 3), 1);
    assert_eq!(count(now(), now() - day * 3), 1);
}

// req: FR-BRD-016 AC 10
#[test]
fn writes_nothing_into_a_home_without_a_known_home_file() {
    let (folder, home) = home();
    let write = || home.write_event(now(), &envelope("write-denied"), Map::new());

    assert!(!write().unwrap());
    assert!(!home.root().exists());
    fs::create_dir_all(home.root()).unwrap();
    fs::write(home.root().join("office.json"), "{}").unwrap();
    let before = tree(folder.path());
    assert!(!write().unwrap());
    let error = home.write_event(now(), &envelope("hook-error"), Map::new());
    assert!(!error.unwrap());
    assert_eq!(tree(folder.path()), before);
    // What `/argani:init` does first: the folder is not taken for old data.
    home.ensure().unwrap();
    assert!(home.root().join("home.json").is_file());
    fs::write(home.root().join("home.json"), "{\"schemaVersion\":2}").unwrap();
    assert!(!write().unwrap());
}

#[test]
fn reports_an_event_folder_that_cannot_be_used() {
    let (_folder, home) = ready();
    let events = home.root().join("events");
    fs::set_permissions(&events, fs::Permissions::from_mode(0o500)).unwrap();
    assert!(
        home.write_event(now(), &envelope("command"), Map::new())
            .is_err()
    );
    fs::set_permissions(&events, fs::Permissions::from_mode(0o700)).unwrap();

    fs::create_dir(file(&home, &days_ago(0))).unwrap();
    assert!(matches!(
        home.read_events(&days_ago(0)),
        Err(Error::Io { .. })
    ));
    assert_eq!(home.events_between(now(), now()).1, 1);
    fs::remove_dir_all(&events).unwrap();
    fs::write(&events, "").unwrap();
    assert!(
        home.write_event(now(), &envelope("command"), Map::new())
            .is_err()
    );
    assert!(matches!(
        home.clean_event_log(&registry_lock(&locks(&home)), now(), &mut |_, _| Ok(())),
        Err(Error::Io { .. })
    ));
}

/// A sparse file of `size` bytes for the date `days` ago.
fn log(home: &ArganiHome, days: u64, size: u64) -> String {
    let date = days_ago(days);
    File::create(file(home, &date))
        .unwrap()
        .set_len(size)
        .unwrap();
    date
}

fn dates(home: &ArganiHome) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(home.root().join("events"))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

fn cleaned(home: &ArganiHome) -> Vec<String> {
    home.clean_event_log(&registry_lock(&locks(home)), now(), &mut |date, path| {
        assert!(path.ends_with(format!("{date}.jsonl")) && path.exists());
        Ok(())
    })
    .unwrap()
}

// req: FR-BRD-016 AC 7
#[test]
fn removes_the_oldest_files_until_the_folder_is_small_and_young_enough() {
    const MEGABYTE: u64 = 1_000_000;
    let (_folder, home) = ready();
    let old: Vec<_> = [5, 4, 3, 2]
        .into_iter()
        .map(|days| log(&home, days, 50 * MEGABYTE))
        .collect();
    log(&home, 1, 25 * MEGABYTE);
    log(&home, 0, 25 * MEGABYTE);

    assert_eq!(cleaned(&home), [old[0].clone()]);

    log(&home, 1, 150 * MEGABYTE);
    log(&home, 0, 150 * MEGABYTE);
    assert_eq!(cleaned(&home), old[1..]);
    assert_eq!(
        dates(&home),
        [days_ago(1), days_ago(0)].map(|date| format!("{date}.jsonl"))
    );
}

#[test]
fn removes_files_older_than_ninety_days_and_leaves_other_names_alone() {
    let (_folder, home) = ready();
    let expired = log(&home, 91, 1);
    log(&home, 90, 1);
    fs::write(home.root().join("events/notes.jsonl"), "").unwrap();
    let events = home.root().join("events");
    for name in [
        "2026-13-01.jsonl",
        "2020-1-1.jsonl",
        "+2020-01-01.jsonl",
        "02020-01-02.jsonl",
        "2020-01-05.jsonl.bak",
    ] {
        fs::write(events.join(name), "").unwrap();
    }
    // Named like a log, but not a file of the log.
    fs::create_dir(events.join("2020-01-03.jsonl")).unwrap();
    std::os::unix::fs::symlink("notes.jsonl", events.join("2020-01-04.jsonl")).unwrap();

    assert_eq!(cleaned(&home), [expired]);
    assert_eq!(dates(&home).len(), 9);
    fs::remove_dir_all(home.root().join("events")).unwrap();
    assert!(cleaned(&home).is_empty());
}

#[test]
fn keeps_a_file_whose_summary_cannot_be_written_or_that_cannot_be_removed() {
    let (_folder, home) = ready();
    let expired = log(&home, 91, 1);

    let refused = home.clean_event_log(&registry_lock(&locks(&home)), now(), &mut |_, path| {
        Err(Error::LedgerUnwritable {
            file: path.to_owned(),
            source: std::io::ErrorKind::PermissionDenied.into(),
        })
    });

    assert!(matches!(refused, Err(Error::LedgerUnwritable { .. })));
    assert!(file(&home, &expired).exists());

    let events = home.root().join("events");
    fs::set_permissions(&events, fs::Permissions::from_mode(0o500)).unwrap();
    let kept = home.clean_event_log(&registry_lock(&locks(&home)), now(), &mut |_, _| Ok(()));
    fs::set_permissions(&events, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(matches!(kept, Err(Error::Io { .. })));
}

#[test]
fn removes_nothing_through_an_event_folder_that_is_a_link() {
    let (folder, home) = ready();
    let outside = folder.path().join("outside");
    fs::create_dir(&outside).unwrap();
    let theirs = outside.join("2020-01-01.jsonl");
    fs::write(&theirs, "").unwrap();
    let events = home.root().join("events");
    if events.exists() {
        fs::remove_dir(&events).unwrap();
    }
    std::os::unix::fs::symlink(&outside, &events).unwrap();

    assert!(cleaned(&home).is_empty());
    assert!(theirs.exists());
}
