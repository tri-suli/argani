//! What the answer of a subcommand adds to what it did: the warnings of the home and the records.

use super::cli_actions::*;
use super::*;

/// The Argani home in a folder that a cloud service synchronises, reached as before.
fn synchronised(fixture: &Fixture) {
    let real = fixture.root.join("Dropbox/argani");
    fs::create_dir(fixture.root.join("Dropbox")).unwrap();
    fs::rename(fixture.home(), &real).unwrap();
    symlink(&real, fixture.home()).unwrap();
}

fn warnings(value: &Value, wanted: &str) -> usize {
    let listed = value["messages"].as_array().into_iter().flatten();
    listed.filter(|found| found["key"] == wanted).count()
}

const UNRELIABLE: &str = "home-filesystem-unreliable";

// req: FR-ARC-025 AC 3
#[test]
fn warns_once_of_a_home_in_a_synchronised_folder() {
    let fixture = task_fixture();
    synchronised(&fixture);
    put(&fixture, "intent.md", &intent());

    let (exit, value) = fixture.json(&["task", "sync", "WEB-12"], "");

    assert_eq!((exit, warnings(&value, UNRELIABLE)), (0, 1), "{value}");
    assert!(message(&value).contains("layanan awan"), "{value}");
    assert!(fixture.home().join("locks/home-filesystem-warned").exists());
    let (_, value) = fixture.json(&["task", "sync", "WEB-12"], "");
    assert_eq!(warnings(&value, UNRELIABLE), 0, "{value}");
}

// req: FR-ARC-025 AC 5
#[test]
fn warns_again_while_the_marker_cannot_be_written() {
    let fixture = task_fixture();
    synchronised(&fixture);
    let free = fixture.root.join("free");
    fs::create_dir(&free).unwrap();
    // Twice, so that every lock file of an update exists before the folder is closed.
    for _ in 0..2 {
        assert_eq!(register(&fixture, &free, &api_answers()).0, 0);
    }
    let locks = fixture.home().join("locks");
    fs::remove_file(locks.join("home-filesystem-warned")).unwrap();
    fs::set_permissions(&locks, fs::Permissions::from_mode(0o500)).unwrap();

    let first = register(&fixture, &free, &api_answers());
    let second = register(&fixture, &free, &api_answers());

    fs::set_permissions(&locks, fs::Permissions::from_mode(0o700)).unwrap();
    for (exit, value) in [first, second] {
        assert_eq!((exit, warnings(&value, UNRELIABLE)), (0, 1), "{value}");
    }
}

#[test]
fn does_not_check_the_home_for_a_hook_or_a_read() {
    let fixture = task_fixture();
    synchronised(&fixture);
    put(&fixture, "intent.md", &intent());

    let (_, value) = fixture.json(&["check", "WEB-12", "intent.md"], "");

    assert_eq!(warnings(&value, UNRELIABLE), 0, "{value}");
    assert!(!fixture.home().join("locks").exists());
}

/// A history whose last line was cut off.
fn cut_history(fixture: &Fixture) {
    put(fixture, "history.jsonl", "{\"time\":\"2026-03-01T");
}

fn skipped(fixture: &Fixture, value: &Value) {
    assert_eq!(warnings(value, "data-line-skipped"), 1, "{value}");
    let file = fixture.task().join("history.jsonl");
    assert!(
        messages(value).contains(&file.display().to_string()),
        "{value}"
    );
}

// req: FR-BRD-012 AC 3
#[test]
fn records_after_a_cut_line_and_warns_of_it() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &intent());
    cut_history(&fixture);

    let (exit, value) = fixture.json(&["task", "approve", "WEB-12", "intent"], "");

    assert_eq!(exit, 0, "{value}");
    skipped(&fixture, &value);
    let history = read(&fixture, "history.jsonl");
    let last: Value = serde_json::from_str(history.lines().last().unwrap()).unwrap();
    assert_eq!(last["kind"], "stage", "{history}");
}

#[test]
fn warns_of_a_damaged_history_after_every_write_action() {
    let split = r#"{"parts":[{"index":2,"description":"Export","reason":"ac-limit","after":[]}]}"#;
    let limit = r#"{"limit":"90m","reason":"x"}"#;
    let link = r#"{"code":"WEB-7","kind":"fix","reason":"x"}"#;
    let session = ["WEB-12", "--session", SESSION];
    let calls: [(Vec<&str>, &str); 6] = [
        (vec!["task", "sync", "WEB-12"], ""),
        ([&["task", "create-snapshot"][..], &session].concat(), ""),
        (vec!["task", "command", "--from-skill"], "cancel WEB-12\n"),
        ([&["factory", "split"][..], &session].concat(), split),
        ([&["factory", "time-limit"][..], &session].concat(), limit),
        ([&["factory", "record-link"][..], &session].concat(), link),
    ];
    for (arguments, input) in calls {
        let fixture = task_fixture();
        specified(&fixture, true);
        cut_history(&fixture);

        let (exit, value) = fixture.json(&arguments, input);

        assert_eq!(exit, 0, "{arguments:?}: {value}");
        skipped(&fixture, &value);
    }
}

#[test]
fn keeps_the_warning_of_an_index_that_cannot_be_written() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &intent());
    fs::create_dir(fixture.home().join("index.db")).unwrap();

    let (exit, value) = fixture.json(&["task", "approve", "WEB-12", "intent"], "");

    assert_eq!(
        (exit, warnings(&value, "index-unwritable")),
        (0, 1),
        "{value}"
    );
}
