use std::fs;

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
