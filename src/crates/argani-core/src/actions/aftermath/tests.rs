use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use argani_platform::lock::Lock;

use super::super::testing::{Fixture, fixture};
use crate::actions::Via;
use crate::home::testing::{holder, locks};
use crate::ledger::{self, Entry};
use crate::snapshot::{self, Marker, Status};
use crate::stage::tests::Folder;

/// A log file that is older than 90 days.
fn old_events(task: &Fixture) -> std::path::PathBuf {
    let folder = task.home.root().join("events");
    fs::create_dir_all(&folder).unwrap();
    let file = folder.join("2026-08-01.jsonl");
    let line = "{\"ts\":\"2026-08-01T00:00:00.000Z\",\"event\":\"hook-error\"}\n";
    fs::write(&file, line).unwrap();
    file
}

fn cleanups(task: &Fixture) -> Vec<u64> {
    let entries = ledger::read(&task.home).unwrap().entries;
    entries
        .iter()
        .filter_map(|entry| match entry {
            Entry::EventsCleanup { deleted, .. } => Some(*deleted),
            _ => None,
        })
        .collect()
}

// req: FR-ARC-004 AC 5
#[test]
fn cleans_the_event_log_after_the_output_of_the_first_write_of_the_day() {
    let task = fixture(Folder::built(&[]));
    let file = old_events(&task);
    let actions = task.actions();
    actions.after_output().unwrap();
    assert!(file.exists(), "no action has written yet");

    actions.sync(&task.task, None).unwrap();
    assert!(file.exists(), "not before the output");

    // The cleanup needs the registry lock.
    let other = locks(&task.home);
    let held = other.acquire(&Lock::Registry, &holder()).unwrap();
    assert!(actions.after_output().is_err());
    assert!(file.exists());
    drop(held);

    actions.sync(&task.task, None).unwrap();
    actions.after_output().unwrap();
    assert!(!file.exists());
    let entries = ledger::read(&task.home).unwrap().entries;
    assert!(entries.iter().any(|entry| matches!(
        entry,
        Entry::EventsSummary { date, counts, .. }
            if date == "2026-08-01" && counts["hookErrors"] == 1
    )));
    assert_eq!(cleanups(&task), [1]);

    // Once a day only.
    old_events(&task);
    actions.sync(&task.task, None).unwrap();
    actions.after_output().unwrap();
    assert!(file.exists());
    assert_eq!(cleanups(&task), [1]);
}

#[test]
fn removes_the_snapshot_and_the_work_folder_of_a_cancelled_reservation() {
    let task = fixture(Folder::built(&[]));
    let project = task.home.project_folder("web");
    fs::create_dir_all(snapshot::snapshot_folder(&project)).unwrap();
    let work = task.home.root().join("tmp/0123456789abcdef");
    fs::create_dir_all(&work).unwrap();
    let marker = Marker {
        schema_version: snapshot::SCHEMA_VERSION,
        task: "WEB-1".to_owned(),
        work_tree: "/work".into(),
        revision: 0,
        status: Status::Reserved,
        work_dir: Some("0123456789abcdef".to_owned()),
        created_at: "2026-12-05T10:00:00.000Z".to_owned(),
        size_bytes: None,
        other: serde_json::Map::new(),
    };
    marker.write(&project).unwrap();
    let trash = || {
        let entries = fs::read_dir(&project).unwrap().flatten();
        entries
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(".trash-"))
            .count()
    };
    let actions = task.actions();
    actions.cancel(&task.task, None, Via::Cli).unwrap();
    assert_eq!(Marker::read(&project).unwrap(), None);
    assert_eq!(trash(), 1, "not before the output");
    assert!(work.exists());
    actions.after_output().unwrap();
    assert_eq!(trash(), 0);
    assert!(!work.exists());
}

#[test]
fn deletes_what_a_stopped_process_left_set_aside_at_the_next_write() {
    let task = fixture(Folder::built(&[]));
    let left = task
        .home
        .project_folder("web")
        .join(".trash-0000000000000001");
    fs::create_dir_all(left.join("files")).unwrap();
    let actions = task.actions();
    actions.sync(&task.task, None).unwrap();
    actions.after_output().unwrap();
    assert!(!left.exists());
}

/// Another process records the cleanup of the day between the check without a lock and the
/// one under it. The ledger is a named pipe for the first read, so that the order is certain.
#[test]
fn looks_again_under_the_registry_lock_whether_the_day_is_cleaned() {
    let task = fixture(Folder::built(&[]));
    let file = old_events(&task);
    let actions = task.actions();
    actions.sync(&task.task, None).unwrap();
    let ledger_file = task.home.ledger_file();
    let cleaned = task.home.root().join("cleaned");
    let own = locks(&task.home);
    let registry = own.acquire(&Lock::Registry, &holder()).unwrap();
    ledger::record_events_cleanup(&task.home, "2026-12-05", 0, &registry).unwrap();
    drop(registry);
    fs::rename(&ledger_file, &cleaned).unwrap();
    let made = Command::new("mkfifo").arg(&ledger_file).status().unwrap();
    assert!(made.success());
    std::thread::scope(|scope| {
        scope.spawn(|| {
            // Returns once the first check reads; it gets no cleanup entry.
            let pipe = fs::OpenOptions::new()
                .write(true)
                .open(&ledger_file)
                .unwrap();
            fs::rename(&cleaned, &ledger_file).unwrap();
            drop(pipe);
        });
        actions.after_output().unwrap();
    });
    assert!(file.exists());
}

#[test]
fn may_be_called_after_an_action_that_failed() {
    let task = fixture(Folder::spec_approved());
    let file = old_events(&task);
    let ledger = task.home.ledger_file();
    fs::write(&ledger, "").unwrap();
    fs::set_permissions(&ledger, fs::Permissions::from_mode(0o400)).unwrap();
    let actions = task.actions();
    actions.cancel(&task.task, None, Via::Cli).unwrap_err();
    // It wrote nothing, so it is not the first write of the day.
    actions.after_output().unwrap();
    assert!(file.exists());
}

/// One log file with every event of PRD-15 section 10.10, one unknown event, one damaged line
/// and one empty line, cleaned by the first write of a day.
// req: FR-RAI-015 AC 1
// req: FR-RAI-015 AC 2
#[test]
fn keeps_only_the_numbers_of_a_log_file_that_it_removes() {
    let task = fixture(Folder::built(&[]));
    let file = old_events(&task);
    const MARKER: &str = "marker-4417";
    let lines = [
        r#"{"event":"dropped"}"#.to_owned(),
        r#"{"event":"agent-start"}"#.to_owned(),
        format!(
            r#"{{"event":"agent-stop","agent":"{MARKER}","run":null,"status":"completed",
               "tokens":{{"input":3,"output":4,"cacheCreation":5,"cacheRead":6}}}}"#
        ),
        r#"{"event":"agent-stop","run":1,"status":"failed","tokens":null}"#.to_owned(),
        r#"{"event":"agent-stop","run":2,"status":"unknown"}"#.to_owned(),
        format!(
            r#"{{"event":"command","command":"{MARKER}","cwd":"/{MARKER}","purpose":"diff",
               "exitCode":0,"timedOut":false,"durationMs":7}}"#
        ),
        r#"{"event":"command","purpose":"acceptance","exitCode":1}"#.to_owned(),
        r#"{"event":"command","purpose":"evidence","exitCode":null,"timedOut":true}"#.to_owned(),
        r#"{"event":"command","purpose":"handover","exitCode":0}"#.to_owned(),
        r#"{"event":"write-denied"}"#.to_owned(),
        r#"{"event":"hook-error"}"#.to_owned(),
        r#"{"event":"internal-error"}"#.to_owned(),
        r#"{"event":"binary-copy-failed"}"#.to_owned(),
        r#"{"event":"session-start"}"#.to_owned(),
        "{damaged".to_owned(),
        String::new(),
    ];
    let content: String = lines
        .iter()
        .map(|line| {
            let line = line.replace('\n', " ");
            let dated = line.replacen('{', r#"{"ts":"2026-08-01T00:00:00.000Z","#, 1);
            // The damaged line stays as it is.
            let line = if line == "{damaged" { line } else { dated };
            format!("{line}\n")
        })
        .collect();
    fs::write(&file, content).unwrap();
    let actions = task.actions();

    actions.sync(&task.task, None).unwrap();
    actions.after_output().unwrap();

    assert!(!file.exists());
    let entries = ledger::read(&task.home).unwrap().entries;
    let counts = entries.iter().find_map(|entry| match entry {
        Entry::EventsSummary { date, counts, .. } if date == "2026-08-01" => Some(counts),
        _ => None,
    });
    let expected = [
        ("lines", 14),
        ("damagedLines", 1),
        ("dropped", 1),
        ("otherEvents", 1),
        ("agentStarts", 1),
        ("agentStops", 3),
        ("agentStopsUnbound", 1),
        ("agentStopsCompleted", 1),
        ("agentStopsFailed", 1),
        ("agentStopsUnknown", 1),
        ("tokensInput", 3),
        ("tokensOutput", 4),
        ("tokensCacheCreation", 5),
        ("tokensCacheRead", 6),
        ("commandsDiff", 1),
        ("commandsAcceptance", 1),
        ("commandsEvidence", 1),
        ("commandsHandover", 1),
        ("commandsFailed", 2),
        ("commandsTimedOut", 1),
        ("commandMilliseconds", 7),
        ("writesDenied", 1),
        ("hookErrors", 1),
        ("internalErrors", 1),
        ("binaryCopyFailures", 1),
    ];
    let expected = expected.map(|(name, count)| (name.to_owned(), count));
    assert_eq!(counts.cloned(), Some(expected.into_iter().collect()));
    let ledger_text = fs::read_to_string(task.home.ledger_file()).unwrap();
    assert!(!ledger_text.contains(MARKER), "{ledger_text}");
}
