//! Outcomes of the subcommands that need their own state: snapshots, a claim that is held, the
//! reason of a split, and an English project.

use super::cli_actions::*;
use super::cli_rounds::*;
use super::*;

fn snapshot(fixture: &Fixture, task: &str) -> (i32, Value) {
    let arguments = ["task", "create-snapshot", task, "--session", SESSION];
    fixture.json(&arguments, "")
}

/// The task and a project directory with one file.
fn with_project_files() -> Fixture {
    let fixture = task_fixture();
    fs::create_dir_all(fixture.root.join("web")).unwrap();
    fs::write(fixture.root.join("web/index.html"), "<p>x</p>\n").unwrap();
    fixture
}

/// The history says that the agent `builder` ran for revision 0.
fn built_once(fixture: &Fixture) {
    let entries = fixture_file("history/valid-entries.jsonl");
    let run = entries.lines().find(|line| line.contains("\"builder\""));
    let run = run.unwrap().replace("\"revision\":1", "\"revision\":0");
    put(fixture, "history.jsonl", &format!("{run}\n"));
}

#[test]
fn refuses_a_project_above_the_limit_of_a_snapshot() {
    let fixture = with_project_files();
    // Sparse files: their size is refused before anything is read.
    for number in 1..=11 {
        let file = fs::File::create(fixture.root.join(format!("web/large-{number}"))).unwrap();
        file.set_len(50_000_000).unwrap();
    }

    let (exit, value) = snapshot(&fixture, "WEB-12");

    assert_eq!(key(&value), "snapshot-too-large", "{exit}: {value}");
    assert!(message(&value).contains("large-"), "{value}");
    assert!(!fixture.home().join("projects/web/snapshot.json").exists());
}

#[test]
fn says_that_a_damaged_snapshot_of_a_started_build_cannot_be_made_again() {
    let fixture = with_project_files();
    assert_eq!(snapshot(&fixture, "WEB-12").0, 0);
    built_once(&fixture);
    let manifest = fixture.home().join("projects/web/snapshot/manifest.json");
    fs::remove_file(manifest).unwrap();

    let (exit, value) = snapshot(&fixture, "WEB-12");

    assert_eq!(key(&value), "snapshot-invalid", "{exit}: {value}");
}

#[test]
fn warns_that_a_snapshot_after_a_revision_lacks_the_earlier_changes() {
    let fixture = with_project_files();
    built_once(&fixture);
    put(&fixture, "revisions/1/revise-note.md", "lebih singkat\n");

    let (exit, value) = snapshot(&fixture, "WEB-12");

    assert_eq!((exit, key(&value)), (0, "snapshot-recreated"), "{value}");
    assert!(read(&fixture, "history.jsonl").contains("snapshot-recreated"));
}

#[test]
fn keeps_a_project_without_a_diff_command_to_one_task() {
    let fixture = with_project_files();
    assert_eq!(snapshot(&fixture, "WEB-12").0, 0);
    let other = fixture.home().join("projects/web/tasks/13-other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("request.md"), "Other\n").unwrap();
    fs::copy(fixture.task().join("task.json"), other.join("task.json")).unwrap();

    let (exit, value) = snapshot(&fixture, "WEB-13");

    assert_eq!((exit, key(&value)), (1, "no-diff-task-active"), "{value}");
    assert!(message(&value).contains("WEB-12"), "{value}");
}

#[test]
fn says_who_goes_on_after_an_answer() {
    for held in [false, true] {
        let fixture = task_fixture();
        put(&fixture, "intent.md", &asking(&intent(), QUESTION));
        sync(&fixture);
        if held {
            claim(&fixture, OTHER_SESSION);
        }

        let (exit, value) = answer(&fixture, "biru");

        assert_eq!(exit, 0, "{value}");
        let next = match held {
            true => "Sesi orkestrator akan melanjutkan task ini.",
            false => "Jalankan /argani:factory WEB-12",
        };
        assert!(message(&value).contains(next), "{value}");
    }
}

#[test]
fn splits_off_a_part_for_the_limit_of_criteria() {
    let fixture = task_fixture();
    let split = r#"{"parts":[{"index":2,"description":"Export","reason":"ac-limit","after":[]}]}"#;
    let arguments = ["factory", "split", "WEB-12", "--session", SESSION];

    let (exit, value) = fixture.json(&arguments, split);

    assert_eq!((exit, key(&value)), (0, "task-split"), "{value}");
    assert_eq!(value["data"]["tasks"][0]["reason"], "ac-limit", "{value}");
}

#[test]
fn speaks_the_language_of_an_english_project() {
    let fixture = task_fixture();
    let file = fixture.home().join("projects/web/project.json");
    let content = fs::read_to_string(&file).unwrap();
    fs::write(&file, content.replace("indonesian", "english")).unwrap();
    put(&fixture, "intent.md", &asking(&intent(), QUESTION));
    sync(&fixture);

    let (exit, value) = answer(&fixture, "biru");
    assert_eq!(exit, 0, "{value}");
    assert!(message(&value).contains("factory WEB-12"), "{value}");

    let (exit, value) = answer(&fixture, "merah");
    assert_eq!((exit, key(&value)), (1, "task-not-waiting"), "{value}");
    let shown = message(&value);
    for indonesian in ["Jalankan", "Lihat", "Perbaiki", "Periksa"] {
        assert!(!shown.contains(indonesian), "{shown}");
    }
}

// req: FR-BRD-025 AC 2
#[test]
fn lets_only_one_of_two_tasks_at_once_snapshot_a_project_without_a_diff() {
    let fixture = with_project_files();
    let other = fixture.home().join("projects/web/tasks/13-other");
    fs::create_dir(&other).unwrap();
    fs::write(other.join("request.md"), "Other\n").unwrap();
    fs::copy(fixture.task().join("task.json"), other.join("task.json")).unwrap();

    let calls = ["WEB-12", "WEB-13"].map(|task| {
        let arguments = ["task", "create-snapshot", task, "--session", SESSION];
        fixture.command(&arguments).spawn().unwrap()
    });
    let mut found = calls.map(|child| {
        let output = child.wait_with_output().unwrap();
        let (exit, value) = line(&output);
        (
            exit,
            value["messages"][0]["key"].as_str().map(str::to_owned),
        )
    });
    found.sort();

    assert_eq!(found[0].0, 0, "{found:?}");
    assert_eq!(
        found[1],
        (1, Some("no-diff-task-active".to_owned())),
        "{found:?}"
    );
}

/// The exit code part of FR-BRD-009 AC 5.
#[test]
fn stops_an_action_that_needs_the_directory_of_a_task_without_its_data() {
    let fixture = with_project_files();
    fs::remove_file(fixture.task().join("task.json")).unwrap();

    let (exit, value) = snapshot(&fixture, "WEB-12");

    assert_eq!((exit, key(&value)), (3, "task-data-invalid"), "{value}");
}

#[test]
fn approves_and_checks_nothing_of_a_task_without_its_data() {
    let relative = r#"{"schemaVersion":1,"createdAt":"","workingDirectory":"","projectRoot":"/",
        "continues":null,"continuesEdited":false,"splitFrom":null,"splitIndex":null,
        "splitReason":null,"after":[]}"#;
    for damage in [None, Some("{"), Some(relative)] {
        let fixture = with_project_files();
        specified(&fixture, false);
        put(
            &fixture,
            "needs-human.md",
            "# Needs human: a\n\n## Visit 1\nReason: protocol-approval\n\
             Stage: needs-spec-approval\nRound: 1\nAsked: 2026-03-01T09:00:00Z\n\
             Source: spec.md\nQuestion: a?\n\n",
        );
        put(
            &fixture,
            "review/round-1/acceptance.md",
            "# Acceptance: a\n",
        );
        let file = fixture.task().join("task.json");
        match damage {
            Some(content) => fs::write(&file, content).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }
        let before = [read(&fixture, "spec.md"), read(&fixture, "needs-human.md")];
        let command = ["task", "command", "--from-skill"];

        for (arguments, input) in [
            (&["task", "approve", "WEB-12", "spec"][..], ""),
            (&["check", "WEB-12", "verification.md"][..], ""),
            (&["check", "WEB-12", "review/round-1/acceptance.md"][..], ""),
            (&command[..], "answer WEB-12 APPROVE\n"),
        ] {
            let (exit, value) = fixture.json(arguments, input);
            assert_eq!((exit, key(&value)), (3, "task-data-invalid"), "{value}");
        }
        let after = [read(&fixture, "spec.md"), read(&fixture, "needs-human.md")];
        assert_eq!(after, before);

        // What needs no working directory goes on.
        let (exit, value) = fixture.json(&["check", "WEB-12", "spec.md"], "");
        assert_eq!(exit, 0, "{value}");
        let (exit, value) = fixture.json(&["task", "sync", "WEB-12"], "");
        assert_eq!(exit, 0, "{value}");
        let (exit, value) = fixture.json(&command, "cancel WEB-12\n");
        assert_eq!(exit, 0, "{value}");
        let (exit, value) = fixture.json(&command, "answer WEB-12 APPROVE\n");
        assert_eq!((exit, key(&value)), (1, "task-closed"), "{value}");
    }
}
