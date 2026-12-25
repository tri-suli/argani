//! The test interface of debug builds, used from outside the process as later flow tests will.
#![cfg(debug_assertions)]

use std::fs;
use std::path::Path;
use std::process::{Command, ExitStatus};
use std::time::Duration;

use argani_platform::{clock, file};

const FOLDER: &str = "TEST_INTERFACE_FOLDER";
const SCENARIO: &str = "TEST_INTERFACE_SCENARIO";

/// Runs `helper_process` in a new process of this test executable.
fn run(scenario: &str, folder: &Path, variable: &str, value: &str) -> ExitStatus {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "helper_process", "--nocapture"])
        .env(SCENARIO, scenario)
        .env(FOLDER, folder)
        .env(variable, value)
        .output()
        .unwrap()
        .status
}

/// Not a test of its own: the body of the helper processes.
#[test]
fn helper_process() {
    let Some(folder) = std::env::var_os(FOLDER) else {
        return;
    };
    let folder = Path::new(&folder);
    match std::env::var(SCENARIO).unwrap().as_str() {
        "write" => {
            file::write_atomic(&folder.join("task.json"), b"new", true).unwrap();
        }
        "clock" => {
            let start = clock::now();
            clock::sleep(Duration::from_secs(3600));
            assert_eq!(clock::now(), start + Duration::from_secs(3600));
            fs::write(folder.join("seen"), clock::rfc3339(start)).unwrap();
        }
        "clock-race" => std::thread::scope(|scope| {
            scope.spawn(|| (0..2000).for_each(|_| clock::sleep(Duration::from_millis(1))));
            (0..20_000).for_each(|_| {
                clock::now();
            });
        }),
        other => panic!("unknown scenario {other}"),
    }
}

#[test]
fn stops_right_after_the_chosen_file_operation() {
    // Create, write, sync, rename, sync the folder: the content changes at the fourth.
    for operation in 1..=6 {
        let folder = tempfile::tempdir().unwrap();
        fs::write(folder.path().join("task.json"), "old").unwrap();

        let status = run(
            "write",
            folder.path(),
            "ARGANI_TEST_CRASH_AFTER_FILE_OPERATION",
            &operation.to_string(),
        );

        assert_eq!(status.success(), operation == 6, "{operation}");
        let content = fs::read_to_string(folder.path().join("task.json")).unwrap();
        let expected = if operation < 4 { "old" } else { "new" };
        assert_eq!(content, expected, "{operation}");
        let entries = fs::read_dir(folder.path()).unwrap().count();
        assert_eq!(entries, if operation < 4 { 2 } else { 1 }, "{operation}");
    }
}

#[test]
fn reads_and_advances_the_fake_clock_without_sleeping() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("clock");
    fs::write(&file, "2026-12-12T09:30:00.000Z\n").unwrap();

    let status = run(
        "clock",
        folder.path(),
        "ARGANI_TEST_CLOCK_FILE",
        file.to_str().unwrap(),
    );

    assert!(status.success());
    let seen = fs::read_to_string(folder.path().join("seen")).unwrap();
    assert_eq!(seen, "2026-12-12T09:30:00.000Z");
    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        "2026-12-12T10:30:00.000Z"
    );
}

#[test]
fn a_reader_never_sees_the_fake_clock_half_written() {
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().join("clock");
    fs::write(&file, "2026-12-12T09:30:00.000Z").unwrap();

    let status = run(
        "clock-race",
        folder.path(),
        "ARGANI_TEST_CLOCK_FILE",
        file.to_str().unwrap(),
    );

    assert!(status.success());
    assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 1);
}

// A fake time far ahead must not make a temporary file of a running writer look old.
#[test]
fn ages_temporary_files_by_the_real_clock() {
    let folder = tempfile::tempdir().unwrap();
    let clock_file = folder.path().join("clock");
    fs::write(&clock_file, "2099-01-01T00:00:00.000Z").unwrap();
    let other = folder.path().join(".tmp-1-other");
    fs::write(&other, "").unwrap();

    let status = run(
        "write",
        folder.path(),
        "ARGANI_TEST_CLOCK_FILE",
        clock_file.to_str().unwrap(),
    );

    assert!(status.success());
    assert!(other.exists());
}
