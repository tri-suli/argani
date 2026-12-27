//! `task command`: `answer`, `cancel`, `revise`, `rework`, and `link`.

use argani_core::home::ArganiHome;
use argani_core::index;

use super::cli_actions::*;
use super::*;

/// `task command` with `text`, as the skill calls it.
fn command(fixture: &Fixture, text: &str) -> (i32, Value) {
    fixture.json(&["task", "command", "--from-skill"], &format!("{text}\n"))
}

/// The task waits for the answers to three questions.
fn asked() -> Fixture {
    let fixture = task_fixture();
    put(
        &fixture,
        "intent.md",
        &fixture_file("intent/valid-three-questions.md"),
    );
    let (exit, value) = fixture.json(&["task", "sync", "WEB-12"], "");
    assert_eq!(exit, 0, "{value}");
    fixture
}

const ANSWERS: &str = "Q1: 2 Q2: \"pesan terkirim\" Q3: Indonesia";

#[test]
fn records_the_answers_of_the_human() {
    let fixture = asked();

    let (exit, value) = command(&fixture, &format!("answer WEB-12 V1 {ANSWERS}"));

    assert_eq!((exit, key(&value)), (0, "answer-recorded"), "{value}");
    assert!(
        message(&value).contains("/argani:factory WEB-12"),
        "{value}"
    );
    let entry = read(&fixture, "needs-human.md");
    assert!(entry.contains("Answer: 2\n"), "{entry}");
    assert!(entry.contains("Via: cli"), "{entry}");
}

#[test]
fn refuses_an_answer_that_does_not_fit_without_writing() {
    let fixture = asked();
    let before = read(&fixture, "needs-human.md");

    for (text, expected) in [
        ("Q1: 9 Q2: a Q3: b", "answer-invalid"),
        ("Q1: 1 Q2: two words Q3: b", "answer-invalid"),
        ("Q1: 1", "answer-invalid"),
        ("V7 CANCEL", "task-not-waiting"),
    ] {
        let (exit, value) = command(&fixture, &format!("answer WEB-12 {text}"));
        assert_eq!((exit, key(&value)), (1, expected), "{text}: {value}");
        assert!(message(&value).contains("WEB-12") || message(&value).contains("Jawaban"));
    }
    let held = hold_task_lock(&fixture);
    let (exit, value) = command(&fixture, &format!("answer WEB-12 {ANSWERS}"));
    assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    drop(held);
    assert_eq!(read(&fixture, "needs-human.md"), before);
}

#[test]
fn cancels_a_task_once() {
    let fixture = task_fixture();

    let (exit, value) = command(&fixture, "cancel WEB-12 tidak jadi");

    assert_eq!((exit, key(&value)), (0, "task-cancelled"), "{value}");
    assert!(message(&value).contains("tidak jadi"), "{value}");
    assert!(read(&fixture, "cancel.md").contains("Reason: tidak jadi"));
    let (exit, value) = command(&fixture, "cancel WEB-12");
    assert_eq!((exit, key(&value)), (1, "task-closed"), "{value}");
}

#[test]
fn names_the_recorded_reason_when_it_finishes_a_cancellation() {
    let fixture = task_fixture();
    // Stopped after its first write.
    let file = "# Cancelled: Add a contact page\n\nCancelled: 2026-03-01T10:00:00Z\nVia: cli\n";
    let file = format!("{file}Reason: alasan pertama\n");
    put(&fixture, "cancel.md", &file);

    let (exit, value) = command(&fixture, "cancel WEB-12 alasan kedua");

    assert_eq!((exit, key(&value)), (0, "task-cancelled"), "{value}");
    assert!(message(&value).contains("alasan pertama"), "{value}");
    assert!(!message(&value).contains("alasan kedua"), "{value}");
    assert_eq!(read(&fixture, "cancel.md"), file);
    let (exit, value) = command(&fixture, "cancel WEB-12");
    assert_eq!((exit, key(&value)), (1, "task-closed"), "{value}");
}

#[test]
fn takes_the_task_by_slug_in_a_named_directory() {
    let fixture = task_fixture();
    let web = fixture.root.join("web").display().to_string();

    for directory in [web.as_str(), "~/web."] {
        let mut call = fixture.command(&["task", "command", "--from-skill"]);
        call.current_dir(&fixture.root);
        let mut child = call.spawn().unwrap();
        let input = format!("cancel contact in {directory}\n");
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let (exit, value) = line(&child.wait_with_output().unwrap());
        assert!(exit <= 1, "{value}");
        assert!(message(&value).contains("WEB-12"), "{value}");
    }
    // `~web` is not under the home of the user.
    let (exit, value) = command(&fixture, "cancel contact in ~web");
    assert_eq!(
        (exit, key(&value)),
        (3, "project-not-registered"),
        "{value}"
    );
    assert!(!message(&value).contains("WEB-12"), "{value}");
}

#[test]
fn refuses_a_text_that_is_no_command() {
    let fixture = task_fixture();
    let before = data(&fixture);

    for text in [
        "",
        "approve WEB-12",
        "answer WEB-12",
        "revise WEB-12 note",
        "rework WEB-12",
        "link WEB-12 --type other",
    ] {
        let (exit, value) = command(&fixture, text);
        assert_eq!((exit, key(&value)), (2, "usage"), "{text}: {value}");
    }
    assert_eq!(data(&fixture), before);
    // `rate` comes with release phase 6.
    assert_eq!(command(&fixture, "rate WEB-12").0, 4);
}

fn revise(fixture: &Fixture, target: &str, note: &str) -> (i32, Value) {
    let arguments = ["task", "command", "--from-skill", "--revise-target", target];
    fixture.json(&arguments, &format!("revise WEB-12 {note}\n"))
}

// req: FR-ARC-009 AC 6
#[test]
fn takes_the_revise_target_with_revise_only() {
    let fixture = task_fixture();
    specified(&fixture, true);
    let before = data(&fixture);

    let target = ["task", "command", "--from-skill", "--revise-target"];
    for (value, text) in [("spec", "cancel WEB-12"), ("plan", "revise WEB-12 pendek")] {
        let (exit, found) = fixture.json(&[&target[..], &[value]].concat(), text);
        assert_eq!((exit, key(&found)), (2, "usage"), "{found}");
    }
    let (exit, found) = command(&fixture, "revise WEB-12 pendek");
    assert_eq!((exit, key(&found)), (2, "usage"), "{found}");
    assert_eq!(data(&fixture), before);

    assert_eq!(revise(&fixture, "spec", "pendek").0, 0);
    assert!(!fixture.task().join("spec.md").exists());
    assert!(read(&fixture, "intent.md").contains("Status: approved"));
}

#[test]
fn does_not_write_while_another_process_holds_the_task() {
    let fixture = task_fixture();
    specified(&fixture, true);
    let before = data(&fixture);
    let _held = hold_task_lock(&fixture);

    for (exit, value) in [
        command(&fixture, "cancel WEB-12"),
        command(&fixture, "rework WEB-12 x"),
        revise(&fixture, "spec", "x"),
    ] {
        assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    }
    assert_eq!(data(&fixture), before);
}

#[test]
fn revises_the_spec_and_keeps_what_was_there() {
    let fixture = task_fixture();
    let (exit, value) = revise(&fixture, "spec", "lebih singkat");
    assert_eq!((exit, key(&value)), (1, "action-not-allowed"), "{value}");
    assert!(message(&value).contains("/argani:task revise"), "{value}");

    specified(&fixture, true);
    let (exit, value) = revise(&fixture, "spec", "lebih singkat");

    assert_eq!((exit, key(&value)), (0, "task-revised"), "{value}");
    assert!(message(&value).contains("spec.md"), "{value}");
    assert!(read(&fixture, "revisions/1/revise-note.md").contains("lebih singkat"));
    assert!(!fixture.task().join("spec.md").exists());
}

#[test]
fn asks_for_rework_only_after_a_review() {
    let fixture = task_fixture();
    specified(&fixture, true);
    let (exit, value) = command(&fixture, "rework WEB-12 warnanya salah");
    assert_eq!((exit, key(&value)), (1, "rework-no-review"), "{value}");

    put(
        &fixture,
        "plan.md",
        &fixture_file("plan/valid-contact-page.md"),
    );
    put(
        &fixture,
        "build.md",
        &fixture_file("build/valid-contact-page.md"),
    );
    put(
        &fixture,
        "review/round-1/checklists.md",
        "# Checklists: round 1\n- code\n",
    );
    put(&fixture, "review/round-1/change.diff", "diff\n");
    put(
        &fixture,
        "review/round-1/spec-before.md",
        &read(&fixture, "spec.md"),
    );
    let (exit, value) = command(&fixture, "rework WEB-12 warnanya salah");

    assert_eq!((exit, key(&value)), (0, "task-rework-recorded"), "{value}");
    assert!(read(&fixture, "review/round-2/review-human.md").contains("warnanya salah"));
}

/// Makes the task of the folder `name` Done.
pub(crate) fn done_task(fixture: &Fixture, name: &str) {
    let folder = fixture.home().join("projects/web/tasks").join(name);
    fs::create_dir_all(folder.join("review/round-2")).unwrap();
    for (name, content) in [
        ("request.md", "Old page\n".to_owned()),
        (
            "review/round-1/checklists.md",
            "# Checklists: round 1\n- code\n".to_owned(),
        ),
        (
            "review/round-2/checklists.md",
            "# Checklists: round 2\n- code\n".to_owned(),
        ),
        ("review/round-2/review-human.md", "CHANGES\n".to_owned()),
        ("decision.md", fixture_file("decision/valid-approve.md")),
        (
            "handover.md",
            "Round: 2\nCompleted: 2026-02-28T00:00:00Z\n".to_owned(),
        ),
    ] {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
}

#[test]
fn changes_the_link_of_a_task() {
    let fixture = task_fixture();
    done_task(&fixture, "07-old");

    let (exit, value) = command(&fixture, "link WEB-12 --to WEB-7 --type fix");
    assert_eq!((exit, key(&value)), (0, "task-link-changed"), "{value}");
    assert!(read(&fixture, "task.json").contains("WEB-7"));

    let (exit, value) = command(&fixture, "link WEB-12 --to WEB-7 --type fix");
    assert_eq!((exit, key(&value)), (1, "task-link-exists"), "{value}");
    let (exit, value) = command(&fixture, "link WEB-12 --type follow-up");
    assert_eq!((exit, key(&value)), (0, "task-link-changed"), "{value}");
    assert!(message(&value).contains("WEB-7"), "{value}");
    let (exit, value) = command(&fixture, "link WEB-12 --type follow-up");
    assert_eq!((exit, &value["messages"]), (0, &json!([])), "{value}");

    let held = hold_task_lock(&fixture);
    let (exit, value) = command(&fixture, "link WEB-12 --remove WEB-7");
    assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    drop(held);
    let (exit, value) = command(&fixture, "link WEB-12 --remove WEB-7");
    assert_eq!((exit, key(&value)), (0, "task-link-changed"), "{value}");
    let (exit, value) = command(&fixture, "link WEB-12 --remove WEB-7");
    assert_eq!((exit, key(&value)), (1, "task-link-not-found"), "{value}");
}

#[test]
fn refuses_an_origin_that_cannot_be_one() {
    let fixture = task_fixture();

    let (exit, value) = command(&fixture, "link WEB-12 --to WEB-12 --type fix");
    assert_eq!((exit, key(&value)), (1, "fixes-origin-invalid"), "{value}");
    let before = data(&fixture);
    for origin in ["WEB-99", "no-such-task"] {
        let (exit, value) = command(&fixture, &format!("link WEB-12 --to {origin} --type fix"));
        assert_eq!((exit, key(&value)), (1, "fixes-origin-invalid"), "{value}");
        assert!(message(&value).contains(origin), "{value}");
    }
    assert_eq!(data(&fixture), before);
}

/// What the board says of the tasks `WEB-7` and `WEB-12`.
fn linked(fixture: &Fixture) -> (Value, u64) {
    let (exit, value) = fixture.json(&["board"], "");
    assert_eq!(exit, 0, "{value}");
    let project = &value["data"]["projects"][0];
    let tasks = project["tasks"].as_array().unwrap();
    let origin = tasks.iter().find(|task| task["code"] == "WEB-7");
    let origin = origin.unwrap_or_else(|| panic!("{value}"));
    let fixes = origin["metrics"]["fixTasks"].as_u64().unwrap();
    (origin["continuedBy"].clone(), fixes)
}

fn links(fixture: &Fixture) -> usize {
    let history = read(fixture, "history.jsonl");
    let entries = history.lines().filter_map(|l| serde_json::from_str(l).ok());
    entries
        .filter(|entry: &Value| entry["kind"] == "link")
        .count()
}

fn task_data(fixture: &Fixture) -> Value {
    serde_json::from_str(&read(fixture, "task.json")).unwrap()
}

// req: FR-BRD-010 AC 3
#[test]
fn keeps_a_link_of_intake_as_the_human_left_it() {
    let fixture = task_fixture();
    done_task(&fixture, "07-old");
    let report = r#"{"code":"WEB-7","kind":"follow-up","reason":"Melanjutkan WEB-7."}"#;
    let record = ["factory", "record-link", "WEB-12", "--session", SESSION];
    let (exit, value) = fixture.json(&record, report);
    assert_eq!(
        (exit, &value["data"]["recorded"]),
        (0, &json!(true)),
        "{value}"
    );
    assert_eq!(key(&value), "task-link-detected", "{value}");

    assert_eq!(command(&fixture, "link WEB-12 --type fix").0, 0);
    assert_eq!(task_data(&fixture)["continues"]["kind"], "fix");
    assert_eq!(linked(&fixture).1, 1);
    assert_eq!(command(&fixture, "link WEB-12 --remove WEB-7").0, 0);
    assert_eq!(linked(&fixture).1, 0);
    assert_eq!(links(&fixture), 3);

    let (exit, value) = fixture.json(&record, report);
    assert_eq!(
        (exit, &value["data"]["recorded"]),
        (0, &json!(false)),
        "{value}"
    );
    let stored = task_data(&fixture);
    assert_eq!(
        (&stored["continues"], &stored["continuesEdited"]),
        (&Value::Null, &json!(true))
    );
}

// req: FR-BRD-010 AC 6
// req: FR-BRD-010 AC 7
#[test]
fn links_a_task_by_hand_once() {
    let fixture = task_fixture();
    done_task(&fixture, "07-old");
    done_task(&fixture, "12-contact");

    let (exit, value) = command(&fixture, "link WEB-12 --to WEB-7 --type fix");

    assert_eq!((exit, key(&value)), (0, "task-link-changed"), "{value}");
    let stored = task_data(&fixture);
    let expected = json!({"code": "WEB-7", "kind": "fix", "detectedBy": "human", "reason": null});
    assert_eq!(stored["continues"], expected);
    assert_eq!(stored["continuesEdited"], true);
    assert_eq!(links(&fixture), 1);
    let before = data(&fixture);
    let (exit, value) = command(&fixture, "link WEB-12 --to WEB-7 --type fix");
    assert_eq!((exit, key(&value)), (1, "task-link-exists"), "{value}");
    assert_eq!(data(&fixture), before);
    // The same kind changes nothing: not the task, not a line of the ledger, and no row of the
    // index, a cache whose file is still written again.
    let task_and_ledger = |fixture: &Fixture| {
        let mut found = data(fixture);
        let ledger = fixture.home().join("ledger.jsonl");
        found.retain(|path, _| path.starts_with(fixture.task()) || *path == ledger);
        found
    };
    // Two changes first: the daily cleanup of the first write leaves the index behind the ledger.
    assert_eq!(command(&fixture, "link WEB-12 --type follow-up").0, 0);
    assert_eq!(command(&fixture, "link WEB-12 --type fix").0, 0);
    let home = ArganiHome::locate(Some(fixture.home().as_os_str()), None).unwrap();
    let (kept, rows) = (task_and_ledger(&fixture), index::read(&home));
    assert!(rows.is_some());
    assert_eq!(command(&fixture, "link WEB-12 --type fix").0, 0);
    assert_eq!(task_and_ledger(&fixture), kept);
    assert_eq!(index::read(&home), rows);
}

// req: FR-BRD-010 AC 8
#[test]
fn removes_a_link_whose_origin_is_gone() {
    let fixture = task_fixture();
    done_task(&fixture, "07-old");
    assert_eq!(command(&fixture, "link WEB-12 --to WEB-7 --type fix").0, 0);
    fs::remove_dir_all(fixture.home().join("projects/web/tasks/07-old")).unwrap();

    let (exit, value) = command(&fixture, "link WEB-12 --remove WEB-11");
    assert_eq!((exit, key(&value)), (1, "task-link-not-found"), "{value}");
    let (exit, value) = command(&fixture, "link WEB-12 --remove WEB-7");
    assert_eq!((exit, key(&value)), (0, "task-link-changed"), "{value}");
    assert_eq!(task_data(&fixture)["continues"], Value::Null);
}

#[test]
fn shows_a_wrong_key_of_a_project_and_keeps_its_done_task() {
    let fixture = task_fixture();
    done_task(&fixture, "07-old");
    let file = fixture.home().join("projects/web/project.json");
    let content = fs::read_to_string(&file).unwrap();
    fs::write(&file, content.replace("verifyCommand", "verifycommand")).unwrap();

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!(exit, 0, "{value}");
    let project = &value["data"]["projects"][0];
    assert!(
        project["error"].to_string().contains("verifycommand"),
        "{value}"
    );
    assert!(
        project["error"].to_string().contains("verifyCommand"),
        "{value}"
    );
    let tasks = project["tasks"].as_array().unwrap();
    let old = tasks.iter().find(|task| task["code"] == "WEB-7").unwrap();
    assert_eq!(old["column"], "Done", "{value}");
}

#[test]
fn revises_the_intent_when_the_target_is_the_intent() {
    let fixture = task_fixture();
    specified(&fixture, true);

    let (exit, value) = revise(&fixture, "intent", "lebih singkat");

    assert_eq!((exit, key(&value)), (0, "task-revised"), "{value}");
    assert!(message(&value).contains("intent.md"), "{value}");
    assert!(!fixture.task().join("intent.md").exists());
}

#[test]
fn keeps_the_lines_of_a_link_reason_out_of_its_message() {
    let fixture = task_fixture();
    done_task(&fixture, "07-old");
    let report = r#"{"code":"WEB-7","kind":"fix","reason":"a\n# b"}"#;
    let record = ["factory", "record-link", "WEB-12", "--session", SESSION];

    let (exit, value) = fixture.json(&record, report);

    assert_eq!((exit, key(&value)), (0, "task-link-detected"), "{value}");
    let shown = message(&value);
    // The reason keeps to the line of the cause; the next step is the second line.
    let lines: Vec<&str> = shown.lines().collect();
    assert!(
        lines.len() == 2 && lines[0].ends_with("(a # b)."),
        "{shown}"
    );
    assert_eq!(task_data(&fixture)["continues"]["reason"], "a\n# b");
}

// req: FR-ART-002 AC 3
#[test]
fn leaves_the_folder_of_the_notes_of_the_human_alone() {
    let fixture = task_fixture();
    specified(&fixture, true);
    put(&fixture, "notes/ide.md", "mine\n");
    for name in ["notes/ide.md", "notes/baru.md"] {
        let input = json!({"session_id": "s1", "cwd": fixture.root, "agent_type": "argani:builder",
            "agent_id": "instance-1", "tool_name": "Write", "tool_input":
            {"file_path": fixture.task().join(name), "content": "theirs"}});
        let output = fixture.call(&["hook", "before-write"], input.to_string().as_bytes());
        let answer = String::from_utf8_lossy(&output.stdout);
        assert!(answer.contains("\"deny\""), "{name}: {answer}");
    }
    let events: String = fs::read_dir(fixture.home().join("events"))
        .unwrap()
        .map(|file| fs::read_to_string(file.unwrap().path()).unwrap())
        .collect();
    assert_eq!(events.matches("\"human-notes\"").count(), 2, "{events}");

    assert_eq!(revise(&fixture, "intent", "lebih singkat").0, 0);

    assert_eq!(read(&fixture, "notes/ide.md"), "mine\n");
    assert!(!fixture.task().join("notes/baru.md").exists());
}

#[test]
fn keeps_the_lines_of_a_rejected_origin_out_of_its_message() {
    let fixture = task_fixture();
    let report = r#"{"code":"WEB\n# 7","kind":"fix","reason":"x"}"#;
    let record = ["factory", "record-link", "WEB-12", "--session", SESSION];

    let (exit, value) = fixture.json(&record, report);

    assert_eq!(key(&value), "task-link-rejected", "{exit}: {value}");
    let shown = message(&value);
    let lines: Vec<&str> = shown.lines().collect();
    assert!(lines.len() == 2 && lines[0].contains("WEB # 7"), "{shown}");
}
