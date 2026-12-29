//! `check`, `task sync`, `task approve`, and `task create-snapshot`.

use super::cli_actions::*;
use super::*;

fn rules(value: &Value) -> Vec<&str> {
    let listed = value["data"]["violations"].as_array().into_iter().flatten();
    listed.filter_map(|found| found["rule"].as_str()).collect()
}

// req: FR-ARC-024 AC 2
#[test]
fn checks_the_artifact_that_the_name_stands_for() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &intent());
    put(&fixture, "review/round-2/review-code.md", "CHANGES\n");
    let before = fixture.files();

    let (exit, value) = fixture.json(&["check", "WEB-12", "intent.md"], "");
    assert_eq!(
        (exit, &value["data"]["violations"]),
        (0, &json!([])),
        "{value}"
    );
    assert_eq!(value["messages"], json!([]));
    let review = ["check", "WEB-12", "review/round-2/review-code.md"];
    let (exit, value) = fixture.json(&review, "");
    assert_eq!(exit, 1, "{value}");
    let found = &value["data"]["violations"][0];
    assert_eq!(found["file"], "review/round-2/review-code.md", "{value}");
    assert_eq!(fixture.files(), before);

    let (exit, value) = fixture.json(&["check", "WEB-12", "spec.md"], "");
    assert_eq!((exit, rules(&value)), (1, vec!["file-missing"]), "{value}");
    let (exit, value) = fixture.json(&["check", "WEB-12", "notes.md"], "");
    assert_eq!((exit, key(&value)), (2, "usage"), "{value}");
    let (exit, value) = fixture.json(&["check", "WEB-99", "intent.md"], "");
    assert_eq!((exit, key(&value)), (3, "task-not-found"), "{value}");
}

// req: FR-ART-019 AC 1
// req: FR-ART-019 AC 2
#[test]
fn lists_every_violation_in_the_language_of_the_project() {
    let fixture = task_fixture();
    let broken = intent()
        .replace("Risk: low\n", "")
        .replace("Date: 2026-12-03", "Date: soon")
        .replace("Status: draft", "Status: agreed");
    put(&fixture, "intent.md", &broken);

    let (exit, value) = fixture.json(&["check", "WEB-12", "intent.md"], "");

    assert_eq!((exit, key(&value)), (1, "artifact-invalid"), "{value}");
    let found: BTreeSet<&str> = rules(&value).into_iter().collect();
    assert!(found.len() >= 3, "{value}");
    let first = &value["data"]["violations"][0];
    assert_eq!(first["file"], "intent.md");
    let text = first["text"].as_str().unwrap();
    assert!(messages(&value).contains(text), "{value}");
    assert!(messages(&value).contains("ditolak"), "{value}");
}

// req: FR-ARC-011 AC 4
#[test]
fn answers_in_the_language_of_the_request_when_the_project_names_none() {
    let fixture = task_fixture();
    let file = fixture.home().join("projects/web/project.json");
    let set = |path: &Path, field: &str, value: Value| {
        let mut content: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
        content[field] = value;
        fs::write(path, content.to_string()).unwrap();
    };
    let mut project = project_json(&fixture.home(), "web");
    project.as_object_mut().unwrap().remove("language");
    fs::write(&file, project.to_string()).unwrap();
    let refusal = || {
        let (exit, value) = fixture.json(&["check", "WEB-12", "intent.md"], "");
        assert_eq!((exit, key(&value)), (1, "artifact-invalid"), "{value}");
        message(&value).contains("ditolak")
    };

    assert!(!refusal());
    let data = fixture.task().join("task.json");
    set(&data, "requestLanguage", json!("id"));
    assert!(refusal());
    set(&data, "requestLanguage", json!("ja"));
    assert!(!refusal());

    // The language that the project names goes first.
    set(&file, "language", json!("indonesian"));
    assert!(refusal());
    set(&data, "requestLanguage", json!("id"));
    set(&file, "language", json!("english"));
    assert!(!refusal());
}

#[test]
fn finds_the_program_of_a_criterion_on_path_and_no_capture_tool() {
    let mut fixture = task_fixture();
    specified(&fixture, false);
    let check = ["check", "WEB-12", "verification.md"];
    let (exit, value) = fixture.json(&check, "");
    assert_eq!(exit, 0, "{value}");

    put(
        &fixture,
        "verification.md",
        &fixture_file("verification/valid-command-and-agent-check.md"),
    );
    let (_, value) = fixture.json(&check, "");
    assert_eq!(rules(&value), ["screenshot-tool-not-found"], "{value}");

    fixture.environment.retain(|(name, _)| *name != "PATH");
    let (_, value) = fixture.json(&check, "");
    assert!(rules(&value).contains(&"ac-command-not-found"), "{value}");
}

#[test]
fn checks_without_waiting_for_the_task() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &intent());
    let _held = hold_task_lock(&fixture);

    assert_eq!(fixture.json(&["check", "WEB-12", "intent.md"], "").0, 0);
}

fn sync(fixture: &Fixture) -> (i32, Value) {
    fixture.json(&["task", "sync", "WEB-12"], "")
}

#[test]
fn writes_the_entry_that_the_stage_waits_for_once() {
    let fixture = task_fixture();
    put(
        &fixture,
        "intent.md",
        &fixture_file("intent/valid-three-questions.md"),
    );

    let (exit, value) = sync(&fixture);

    assert_eq!((exit, &value["messages"]), (0, &json!([])), "{value}");
    let entry = read(&fixture, "needs-human.md");
    assert!(entry.contains("Reason: agent-question"), "{entry}");
    assert_eq!(sync(&fixture).0, 0);
    assert_eq!(read(&fixture, "needs-human.md"), entry);
}

// req: FR-ARC-006 AC 2
#[test]
fn locks_a_task_outside_its_folder_and_the_project() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &intent());
    let lock = fixture.home().join("locks/tasks/web/12.lock");
    assert!(!lock.exists());

    let (exit, value) = sync(&fixture);

    assert_eq!(exit, 0, "{value}");
    let mode = fs::metadata(&lock).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let names = |folder: &Path| -> BTreeSet<String> {
        let entries = fs::read_dir(folder).unwrap();
        let name = |entry: fs::DirEntry| entry.file_name().into_string().unwrap();
        entries.map(|entry| name(entry.unwrap())).collect()
    };
    let expected = ["history.jsonl", "intent.md", "request.md", "task.json"];
    assert_eq!(names(&fixture.task()), expected.map(str::to_owned).into());
    assert!(names(&fixture.root.join("web")).is_empty());
}

#[test]
fn refuses_to_sync_a_task_that_is_closed_claimed_or_locked() {
    let fixture = task_fixture();
    claim(&fixture, OTHER_SESSION);
    let (exit, value) = fixture.json(&["task", "sync", "WEB-12", "--session", SESSION], "");
    assert_eq!((exit, key(&value)), (1, "task-busy"), "{value}");

    let held = hold_task_lock(&fixture);
    let (exit, value) = sync(&fixture);
    assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    drop(held);

    put(&fixture, "cancel.md", "# Cancelled: x\n");
    // The first call records what a cancellation that stopped here left out.
    let (exit, value) = sync(&fixture);
    assert_eq!(exit, 0, "{value}");
    assert_eq!(read(&fixture, "cancel.md"), "# Cancelled: x\n");
    let (exit, value) = sync(&fixture);
    assert_eq!((exit, key(&value)), (1, "task-closed"), "{value}");
    assert!(message(&value).contains("Dibatalkan"), "{value}");
}

/// The daily cleanup runs after the output, also of an action that was refused.
#[test]
fn cleans_the_event_log_after_the_answer_of_a_write() {
    let fixture = task_fixture();
    let ledger = fixture.home().join("ledger.jsonl");
    put(
        &fixture,
        "intent.md",
        &fixture_file("intent/valid-three-questions.md"),
    );

    assert_eq!(sync(&fixture).0, 0);

    let recorded = fs::read_to_string(ledger).unwrap();
    assert!(recorded.contains("events-cleanup"), "{recorded}");
}

fn approve(fixture: &Fixture, gate: &str) -> (i32, Value) {
    fixture.json(&["task", "approve", "WEB-12", gate], "")
}

#[test]
fn approves_the_document_that_waits_for_it() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &intent());

    let (exit, value) = approve(&fixture, "spec");
    assert_eq!((exit, key(&value)), (1, "action-not-allowed"), "{value}");
    assert!(message(&value).contains("Intake"), "{value}");

    let (exit, value) = approve(&fixture, "intent");
    assert_eq!((exit, &value["messages"]), (0, &json!([])), "{value}");
    assert!(read(&fixture, "intent.md").contains("Status: approved by argani on 2026-03-01"));

    specified(&fixture, false);
    let (exit, value) = approve(&fixture, "spec");
    assert_eq!(exit, 0, "{value}");
    assert!(read(&fixture, "spec.md").contains("Status: approved by argani"));
}

#[test]
fn refuses_to_approve_a_broken_document_and_a_busy_task() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &intent().replace("Risk: low\n", ""));
    let before = read(&fixture, "intent.md");

    let (exit, value) = approve(&fixture, "intent");
    assert_eq!((exit, key(&value)), (1, "artifact-invalid"), "{value}");
    assert!(
        message(&value).contains("argani task approve WEB-12 intent"),
        "{value}"
    );

    claim(&fixture, OTHER_SESSION);
    let arguments = ["task", "approve", "WEB-12", "intent", "--session", SESSION];
    let (exit, value) = fixture.json(&arguments, "");
    assert_eq!((exit, key(&value)), (1, "task-busy"), "{value}");

    let _held = hold_task_lock(&fixture);
    let (exit, value) = approve(&fixture, "intent");
    assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    assert_eq!(read(&fixture, "intent.md"), before);
}

fn create_snapshot(fixture: &Fixture, task: &str) -> (i32, Value) {
    let arguments = ["task", "create-snapshot", task, "--session", SESSION];
    fixture.json(&arguments, "")
}

#[test]
fn copies_the_project_once_for_a_task() {
    let fixture = task_fixture();
    specified(&fixture, true);
    fs::write(fixture.root.join("web/index.html"), "<p>").unwrap();
    let held = hold_task_lock(&fixture);
    let (exit, value) = create_snapshot(&fixture, "WEB-12");
    assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    drop(held);

    let (exit, value) = create_snapshot(&fixture, "WEB-12");
    assert_eq!((exit, &value["messages"]), (0, &json!([])), "{value}");
    let snapshot = fixture.home().join("projects/web/snapshot.json");
    let first = fs::read(&snapshot).unwrap();
    assert_eq!(create_snapshot(&fixture, "WEB-12").0, 0);
    assert_eq!(fs::read(&snapshot).unwrap(), first);

    put(&fixture, "cancel.md", "# Cancelled: x\n");
    let (exit, value) = create_snapshot(&fixture, "WEB-12");
    assert_eq!((exit, key(&value)), (1, "task-closed"), "{value}");
}

#[test]
fn adds_what_the_action_skipped_to_its_answer() {
    let fixture = task_fixture();
    fs::write(fixture.home().join("ledger.jsonl"), "not json\n").unwrap();
    put(&fixture, "intent.md", &intent());

    let (exit, value) = approve(&fixture, "intent");

    assert_eq!((exit, key(&value)), (0, "data-line-skipped"), "{value}");
    assert!(message(&value).contains("ledger.jsonl"), "{value}");
}

#[test]
fn reads_no_file_for_a_name_that_is_no_artifact() {
    let fixture = task_fixture();
    let locked = fixture.task().join("notes");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    let (exit, value) = fixture.json(&["check", "WEB-12", "notes.md"], "");

    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!((exit, key(&value)), (2, "usage"), "{value}");
}

// req: FR-ART-028 AC 1
#[test]
fn tells_the_human_of_their_actions_when_the_spec_is_approved() {
    let fixture = task_fixture();
    specified(&fixture, false);
    let verification = fixture_file("verification/valid-human-action.md");
    put(&fixture, "verification.md", &verification);

    let (exit, value) = approve(&fixture, "spec");

    assert_eq!(exit, 0, "{value}");
    let messages = value["messages"].as_array().unwrap();
    let notice = messages
        .iter()
        .find(|message| message["key"] == "human-action-notice");
    let shown = notice.unwrap_or_else(|| panic!("{value}"))["text"].to_string();
    for part in [
        "AC-2",
        "privileged-access",
        "revise",
        "jalankan `sudo systemctl restart app`, lalu buka /health",
    ] {
        assert!(shown.contains(part), "{shown}");
    }
    assert!(!fixture.task().join("needs-human.md").exists());
    assert!(read(&fixture, "history.jsonl").contains("human-action-notice"));
    let (_, board) = fixture.json(&["board"], "");
    let task = &board["data"]["projects"][0]["tasks"][0];
    assert_eq!(task["stage"], "needs-build", "{board}");
}

/// The Argani home on another machine: another folder of the user, and no folder of the project.
// req: FR-ARC-015 AC 1
#[test]
fn syncs_a_copied_home_as_the_original() {
    let questions = fixture_file("intent/valid-three-questions.md");
    let cases = [
        (0, vec![]),
        (0, vec![("intent.md", intent())]),
        (0, vec![("intent.md", questions)]),
        (0, vec![("intent.md", "not an intent".to_owned())]),
        (0, vec![("cancel.md", "# Cancelled: x\n".to_owned())]),
    ];
    for (exit, files) in cases {
        let (original, other) = (task_fixture(), Fixture::without_home());
        for (name, content) in &files {
            put(&original, name, content);
        }
        for (path, content) in original.files() {
            let copy = other.root.join(path.strip_prefix(&original.root).unwrap());
            fs::create_dir_all(copy.parent().unwrap()).unwrap();
            fs::write(copy, content).unwrap();
        }
        let left = |fixture: &Fixture| -> BTreeMap<PathBuf, String> {
            let home = fixture.home().display().to_string();
            let found = data(fixture).into_iter();
            let found = found.filter(|(path, _)| !path.ends_with("index.db"));
            found
                .map(|(path, content)| {
                    let path = path.strip_prefix(&fixture.root).unwrap().to_owned();
                    (path, text(&content).replace(&home, "HOME"))
                })
                .collect()
        };
        assert_eq!(left(&original), left(&other));

        let expected = sync(&original);
        assert_eq!(expected.0, exit, "{files:?}: {}", expected.1);
        let asks = files
            .iter()
            .any(|(_, content)| content.contains("Question:"));
        assert_eq!(!read(&original, "needs-human.md").is_empty(), asks);
        let written = left(&original);
        fs::remove_dir_all(original.root.join("web")).unwrap();
        let found = sync(&other);

        let answer = |value: &Value, fixture: &Fixture| {
            let home = fixture.home().display().to_string();
            value.to_string().replace(&home, "HOME")
        };
        assert_eq!(found.0, expected.0, "{}", found.1);
        assert_eq!(answer(&found.1, &other), answer(&expected.1, &original));
        assert_eq!(left(&other), written);
    }
}

/// Before the first write the action stops. After it, the action is done and only warns.
// req: FR-TEC-008 AC 10
#[test]
fn reports_the_same_ledger_problem_as_an_error_and_as_a_warning() {
    let new = || {
        let fixture = task_fixture();
        put(&fixture, "intent.md", &intent());
        fixture
    };
    let ledger = |fixture: &Fixture| fixture.home().join("ledger.jsonl");
    let approve = ["task", "approve", "WEB-12", "intent"];
    let line = {
        let fixture = new();
        assert_eq!(fixture.json(&approve, "").0, 0);
        fs::read_to_string(ledger(&fixture)).unwrap()
    };

    let refused = new();
    fs::write(ledger(&refused), "").unwrap();
    fs::set_permissions(ledger(&refused), fs::Permissions::from_mode(0o400)).unwrap();
    let (exit, error) = refused.json(&approve, "");
    assert_eq!((exit, key(&error)), (3, "ledger-unwritable"), "{error}");
    assert_eq!(read(&refused, "intent.md"), intent());

    // The ledger can be opened, but it is longer than a file of this process may become.
    let mut warned = new();
    warned
        .environment
        .push(("LLVM_PROFILE_FILE", "/dev/null".to_owned()));
    // Only a summary that differs from the last one is added.
    let old = line.replace("\"column\":\"Spec\"", "\"column\":\"Intent\"");
    assert_ne!(old, line);
    fs::write(ledger(&warned), old.repeat(400_000 / old.len())).unwrap();
    let call = warned.command(&approve);
    let mut limited = Command::new("/bin/sh");
    limited
        .args(["-c", "trap '' XFSZ; ulimit -f 256; exec \"$0\" \"$@\""])
        .arg(call.get_program())
        .args(call.get_args())
        .env_clear()
        .envs(
            call.get_envs()
                .filter_map(|(name, value)| Some((name, value?))),
        )
        .current_dir(call.get_current_dir().unwrap());
    let output = limited.output().unwrap();
    let (exit, warning) = super::line(&output);
    assert_eq!((exit, key(&warning)), (0, "ledger-unwritable"), "{warning}");
    assert_eq!(warning["result"], "ok");
    assert!(read(&warned, "intent.md").contains("Status: approved"));

    // The same entry of the catalog: only the file and the reason of the system differ.
    let words = |value: &Value, fixture: &Fixture| {
        let file = ledger(fixture).display().to_string();
        let shown = message(value).to_owned();
        let (before, rest) = shown.split_once(&file).unwrap();
        let (between, _) = rest.split_once(": ").unwrap();
        let (_, action) = rest.split_once('\n').unwrap();
        [before, between, action].map(str::to_owned)
    };
    assert_eq!(words(&error, &refused), words(&warning, &warned));
}
