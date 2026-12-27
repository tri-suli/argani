//! `board` and `board --write`.

use super::cli_actions::*;
use super::*;

/// The board of a successful call: the projects with the codes of their tasks.
fn tasks_shown(value: &Value) -> Vec<(String, Vec<String>)> {
    let projects = value["data"]["projects"].as_array().into_iter().flatten();
    projects
        .map(|project| {
            let tasks = project["tasks"].as_array().into_iter().flatten();
            let codes = tasks.map(|task| task["code"].as_str().unwrap_or_default().to_owned());
            let name = project["name"].as_str().unwrap_or_default().to_owned();
            (name, codes.collect())
        })
        .collect()
}

/// A second project, `api`, with `API-7`.
fn with_two_projects() -> Fixture {
    let fixture = Fixture::new();
    fixture.project("api", "API", &fixture.root.join("api"));
    let task = fixture.home().join("projects/api/tasks/07-login");
    fs::create_dir_all(&task).unwrap();
    fs::write(task.join("request.md"), "Fix the login\n").unwrap();
    fixture
}

#[test]
fn shows_the_project_of_the_directory_or_every_project() {
    let fixture = with_two_projects();
    let web = ("web".to_owned(), vec!["WEB-12".to_owned()]);
    let api = ("api".to_owned(), vec!["API-7".to_owned()]);

    let (exit, one) = fixture.json(&["board"], "");
    assert_eq!((exit, tasks_shown(&one)), (0, vec![web.clone()]));

    for (arguments, text) in [
        (["board", "--all"], ""),
        (["board", "--from-skill"], "--all\n"),
    ] {
        let (exit, every) = fixture.json(&arguments, text);
        let found = tasks_shown(&every);
        assert_eq!((exit, found), (0, vec![api.clone(), web.clone()]));
    }
    let skill = fixture.json(&["board", "--from-skill"], "\n");
    assert_eq!(skill, (0, one));
    let outside = fixture.root.display().to_string();
    let (exit, value) = fixture.json(&["board", "--dir", &outside], "");
    assert_eq!((exit, key(&value)), (3, "project-not-registered"));
    assert!(message(&value).contains(&outside));
}

// req: FR-BRD-001 AC 3
#[test]
fn shows_an_empty_board_without_creating_the_home() {
    let fixture = Fixture::without_home();

    let (exit, value) = fixture.json(&["board", "--all"], "");

    assert_eq!(exit, 0);
    assert_eq!(value["data"]["projects"], json!([]));
    assert!(!fixture.home().exists());
}

// req: FR-BRD-012 AC 2
#[test]
fn leaves_every_file_as_it_is_however_often_the_board_is_shown() {
    let fixture = with_two_projects();
    let history = "{\"ts\":\"2026-03-01T09:00:00.000Z\"";
    fs::write(fixture.task().join("history.jsonl"), history).unwrap();
    let before = fixture.files();

    for _ in 0..10 {
        assert_eq!(fixture.json(&["board", "--all"], "").0, 0);
    }

    assert_eq!(fixture.files(), before);
}

#[test]
fn warns_about_the_damaged_lines_of_a_history() {
    let fixture = Fixture::new();
    let history = fixture.task().join("history.jsonl");
    fs::write(&history, "not json\n{\"ts\":\"2026").unwrap();

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!((exit, key(&value)), (0, "data-line-skipped"), "{value}");
    assert_eq!(value["messages"].as_array().map(Vec::len), Some(1));
    let shown = message(&value);
    assert!(shown.starts_with("2 "), "{shown}");
    assert!(shown.contains(&history.display().to_string()), "{shown}");
}

// req: FR-BRD-018 AC 3, FR-BRD-018 AC 4
#[test]
fn writes_the_derived_board_to_board_json_and_nothing_else() {
    let fixture = with_two_projects();
    let file = fixture.home().join("board.json");
    let stale = json!({"projects": [{"name": "web", "tasks": [
        {"code": "WEB-12", "stage": "done"}]}]});
    fs::write(&file, stale.to_string()).unwrap();
    let mut before = fixture.files();

    let (_, shown) = fixture.json(&["board", "--all"], "");
    let (exit, written) = fixture.json(&["board", "--write"], "");

    let stage = &shown["data"]["projects"][1]["tasks"][0]["stage"];
    assert_eq!(stage, "needs-intake");
    assert_eq!((exit, &written["data"]), (0, &json!({})));
    let content = fs::read(&file).unwrap();
    let found: Value = serde_json::from_slice(&content).unwrap();
    assert_eq!(found, shown["data"]);
    let mut after = fixture.files();
    before.remove(&file);
    after.remove(&file);
    assert_eq!(after, before);
}

#[test]
fn reports_a_board_that_cannot_be_written() {
    let fixture = Fixture::new();
    let file = fixture.home().join("board.json");
    fs::create_dir(&file).unwrap();

    let (exit, value) = fixture.json(&["board", "--write"], "");

    assert_eq!((exit, key(&value)), (3, "board-export-failed"), "{value}");
    assert!(message(&value).contains(&file.display().to_string()));
}

#[test]
fn creates_a_private_home_to_write_the_first_board() {
    let fixture = Fixture::without_home();

    let (exit, value) = fixture.json(&["board", "--write"], "");

    assert_eq!(exit, 0, "{value}");
    let home = fixture.home();
    let mode = fs::metadata(&home).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    for entry in ["home.json", "projects", "events", "board.json"] {
        assert!(home.join(entry).exists(), "{entry}");
    }
}

#[test]
fn replaces_the_board_file_as_a_whole() {
    let fixture = Fixture::new();
    let file = fixture.home().join("board.json");
    let copy = fixture.root.join("old-board.json");
    fs::write(&file, "old").unwrap();
    // The same file under another name, which a write in place would change.
    fs::hard_link(&file, &copy).unwrap();

    assert_eq!(fixture.json(&["board", "--write"], "").0, 0);

    assert_eq!(fs::read_to_string(&copy).unwrap(), "old");
    assert_ne!(fs::read_to_string(&file).unwrap(), "old");
}

/// `WEB-12` in the board that `--all` shows.
fn web(value: &Value) -> &Value {
    let projects = value["data"]["projects"].as_array().into_iter().flatten();
    let mut found = projects.filter(|project| project["name"] == "web");
    found.next().unwrap_or(&Value::Null)
}

/// Writes `changed` into the `project.json` of `web`.
fn configure(fixture: &Fixture, changed: Value) {
    let file = fixture.home().join("projects/web/project.json");
    let mut settings: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    let keys = changed.as_object().into_iter().flatten();
    for (key, value) in keys {
        settings[key] = value.clone();
    }
    fs::write(file, settings.to_string()).unwrap();
}

// req: FR-BRD-006 AC 2
#[test]
fn warns_of_every_invalid_value_of_a_project_in_one_line() {
    let fixture = Fixture::new();
    configure(&fixture, json!({"acLimit": 0, "checklists": ["human"]}));

    let (exit, value) = fixture.json(&["board", "--all"], "");

    assert_eq!(
        (exit, key(&value)),
        (0, "project-config-invalid"),
        "{value}"
    );
    assert_eq!(value["messages"].as_array().map(Vec::len), Some(1));
    let shown = message(&value);
    for part in ["acLimit", "; ", "checklists"] {
        assert!(shown.contains(part), "{shown}");
    }
    let problems = web(&value)["error"]["problems"].as_array().map(Vec::len);
    assert_eq!(problems, Some(2), "{value}");
}

#[test]
fn suggests_the_key_that_a_wrong_one_was_meant_to_be() {
    let fixture = Fixture::new();
    configure(&fixture, json!({"verifycommand": "npm test"}));

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!(
        (exit, key(&value)),
        (0, "project-config-invalid"),
        "{value}"
    );
    let file = fixture.home().join("projects/web/project.json");
    let expected = format!(
        "Konfigurasi proyek web tidak valid: kunci verifycommand: tidak dikenal (mungkin \
         maksudnya verifyCommand).\nPerbaiki nilai itu lewat /argani:init, atau sunting {} lalu \
         ulangi perintah.",
        file.display()
    );
    assert_eq!(message(&value), expected);
}

#[test]
fn keeps_a_key_with_a_line_break_on_the_line_of_the_cause() {
    let fixture = Fixture::new();
    configure(&fixture, json!({"a\nb": 1}));

    let (_, value) = fixture.json(&["board"], "");

    let shown = message(&value);
    let cause = shown.lines().next().unwrap_or_default();
    assert!(cause.contains("kunci a b:"), "{shown}");
    assert_eq!(shown.lines().count(), 2, "{shown}");
}

#[test]
fn warns_of_no_project_that_the_board_does_not_show() {
    let fixture = Fixture::new();
    let other = fixture.root.join("api");
    fs::create_dir(&other).unwrap();
    fixture.project("api", "API", &other);
    let file = fixture.home().join("projects/api/project.json");
    fs::write(file, "{").unwrap();

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!((exit, &value["messages"]), (0, &json!([])), "{value}");
    let (_, all) = fixture.json(&["board", "--all"], "");
    assert_eq!(key(&all), "project-config-invalid", "{all}");
}

// req: FR-BRD-006 AC 3
#[test]
fn shows_a_project_with_a_damaged_file_and_its_tasks_waiting() {
    let fixture = Fixture::new();
    let file = fixture.home().join("projects/web/project.json");
    fs::write(&file, "{").unwrap();

    let (exit, value) = fixture.json(&["board", "--all"], "");

    assert_eq!(
        (exit, key(&value)),
        (0, "project-config-invalid"),
        "{value}"
    );
    let project = web(&value);
    let problem = project["error"]["problems"][0]["problem"].as_str();
    assert!(problem.is_some_and(|text| !text.is_empty()), "{project}");
    assert_eq!(project["tasks"][0]["slug"], "contact", "{project}");
    assert_eq!(project["tasks"][0]["column"], "Needs human", "{project}");
}

// req: FR-BRD-009 AC 2
#[test]
fn keeps_the_column_of_a_task_without_its_data_and_warns() {
    let fixture = task_fixture();
    specified(&fixture, true);
    let (_, before) = fixture.json(&["board"], "");
    fs::remove_file(fixture.task().join("task.json")).unwrap();

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!(exit, 0, "{value}");
    let task = &web(&value)["tasks"][0];
    assert_eq!(task["column"], web(&before)["tasks"][0]["column"]);
    let warnings = task["warnings"].to_string();
    assert!(warnings.contains("task-data-invalid"), "{warnings}");
}

// req: FR-BRD-014 AC 6
#[test]
fn keeps_the_tokens_of_a_run_without_the_event_log() {
    let fixture = task_fixture();
    put(
        &fixture,
        "history.jsonl",
        &fixture_file("history/valid-entries.jsonl"),
    );
    let tokens = |fixture: &Fixture| {
        assert_eq!(fixture.json(&["board", "--write"], "").0, 0);
        let board = fs::read(fixture.home().join("board.json")).unwrap();
        let board: Value = serde_json::from_slice(&board).unwrap();
        board["projects"][0]["tasks"][0]["metrics"]["tokens"].clone()
    };
    let before = tokens(&fixture);
    assert_eq!(before["total"], 10, "{before}");

    fs::remove_dir_all(fixture.home().join("events")).unwrap();

    assert_eq!(tokens(&fixture), before);
}

#[test]
fn warns_in_the_data_of_a_related_project_that_is_not_registered() {
    let fixture = Fixture::new();
    configure(&fixture, json!({"relatedProjects": ["ghost"]}));

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!((exit, &value["messages"]), (0, &json!([])), "{value}");
    let expected = json!([{"key": "related-project-unreadable", "detail": {"project": "ghost"}}]);
    assert_eq!(web(&value)["warnings"], expected, "{value}");
}

#[test]
fn shows_a_claim_as_lapsed_and_a_session_as_no_longer_waiting() {
    let fixture = Fixture::new();
    let claim = json!({"schemaVersion": 1, "session": SESSION, "agentSession": null,
        "claimedAt": CLOCK, "lastActivityAt": CLOCK, "hookCheckedAt": CLOCK, "waiting": true,
        "waitUntil": "2026-03-01T12:00:00Z", "runningAgents": []});
    let file = fixture.home().join("projects/web/claims/12.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, claim.to_string()).unwrap();
    let shown = |time: &str| {
        fs::write(fixture.root.join("clock"), time).unwrap();
        let (exit, value) = fixture.json(&["board"], "");
        assert_eq!(exit, 0, "{value}");
        let claim = &web(&value)["tasks"][0]["claim"];
        (claim["valid"].clone(), claim["waiting"].clone())
    };

    assert_eq!(
        shown("2026-03-01T10:00:10.000Z"),
        (json!(true), json!(true))
    );
    assert_eq!(
        shown("2026-03-01T10:00:11.000Z"),
        (json!(true), json!(false))
    );
    assert_eq!(
        shown("2026-03-01T10:40:00.000Z"),
        (json!(false), json!(false))
    );
}

#[test]
fn writes_the_choices_of_single_and_multiple_questions_to_board_json() {
    let fixture = Fixture::new();
    let second = "Context: Situs belum punya teks konfirmasi.";
    let intent = fixture_file("intent/valid-three-questions.md").replace(
        second,
        &format!("{second}\nChoice: multiple\n1. surel\n2. formulir"),
    );
    fs::write(fixture.task().join("intent.md"), intent).unwrap();
    let (exit, value) = fixture.json(&["task", "sync", "WEB-12"], "");
    assert_eq!(exit, 0, "{value}");

    let (exit, value) = fixture.json(&["board", "--write"], "");

    assert_eq!(exit, 0, "{value}");
    let content = fs::read(fixture.home().join("board.json")).unwrap();
    let board: Value = serde_json::from_slice(&content).unwrap();
    let questions = &board["projects"][0]["tasks"][0]["questions"];
    let asked = |number: usize| {
        let question = &questions[number];
        (question["choice"].clone(), question["options"].clone())
    };
    let single = json!(["info@contoh.test", "halo@contoh.test"]);
    assert_eq!(asked(0), (json!("single"), single), "{questions}");
    let multiple = json!(["surel", "formulir"]);
    assert_eq!(asked(1), (json!("multiple"), multiple), "{questions}");
}

/// The time zone and the language of the system change nothing, as neither is in the output.
#[test]
fn shows_the_same_board_in_every_time_zone_and_language_of_the_system() {
    let mut fixture = with_two_projects();
    let expected = fixture.call(&["board", "--all"], b"").stdout;
    let shown: Value = serde_json::from_slice(&expected).unwrap();
    assert_eq!(tasks_shown(&shown).len(), 2);
    let systems = [
        ("Asia/Jakarta", "id_ID.UTF-8"),
        ("America/St_Johns", "tr_TR.UTF-8"),
        ("UTC-14", "C"),
    ];
    for (zone, language) in systems.into_iter().cycle().take(100) {
        let names = ["TZ", "LANG", "LC_ALL"];
        let values = [zone, language, language].map(str::to_owned);
        let before = fixture.environment.len();
        fixture.environment.extend(names.into_iter().zip(values));

        let found = fixture.call(&["board", "--all"], b"").stdout;

        assert_eq!(text(&found), text(&expected), "{zone} {language}");
        fixture.environment.truncate(before);
    }
}

/// The files of the Argani home by their path, without the folder of the fixture and without the
/// temporary files that a stop leaves. Only the JSON files have their content.
fn files_left(fixture: &Fixture) -> BTreeMap<PathBuf, String> {
    let root = fixture.root.to_string_lossy().into_owned();
    let mut found = data(fixture);
    found.retain(|path, _| !path.to_string_lossy().contains(".tmp-"));
    found
        .into_iter()
        .map(|(path, content)| {
            let is_json = path
                .extension()
                .is_some_and(|extension| extension == "json");
            let content = if is_json {
                text(&content)
            } else {
                String::new()
            };
            let path = path.strip_prefix(&fixture.root).unwrap().to_owned();
            (path, content.replace(&root, "ROOT"))
        })
        .collect()
}

/// Runs `arguments` in a new fixture for each file operation, stopped right after it. Every JSON
/// file is then the old or the new one, and the same call again leaves the files of a call that
/// was never stopped.
fn stopped_everywhere(new: fn() -> Fixture, arguments: &[&str], input: &str) {
    let done = new();
    let old = files_left(&done);
    assert_eq!(done.json(arguments, input).0, 0);
    let expected = files_left(&done);
    assert_ne!(old, expected);
    let mut stops = 0;
    for operation in 1.. {
        let mut fixture = new();
        // A call that stops must not leave a damaged coverage profile.
        fixture.environment.extend([
            ("LLVM_PROFILE_FILE", "/dev/null".to_owned()),
            (
                "ARGANI_TEST_CRASH_AFTER_FILE_OPERATION",
                operation.to_string(),
            ),
        ]);
        let ended = fixture.call(arguments, input.as_bytes()).status.success();
        fixture.environment.pop();
        let left = files_left(&fixture);
        assert!(
            old.keys().all(|path| left.contains_key(path)),
            "{operation}"
        );
        for (path, content) in left {
            assert!(
                [old.get(&path), expected.get(&path)].contains(&Some(&content)),
                "{operation}: {}",
                path.display()
            );
        }
        if ended {
            break;
        }
        stops += 1;
        let (exit, value) = fixture.json(arguments, input);
        assert_eq!(exit, 0, "{operation}: {value}");
        assert_eq!(files_left(&fixture), expected, "{operation}");
    }
    assert!(stops >= 4, "{stops}");
}

#[test]
fn leaves_whole_files_wherever_a_registration_or_an_export_stops() {
    let answers = json!({"name": "web", "prefix": "WEB", "verifyCommand": "npm test"});
    let register = ["project", "register"];
    stopped_everywhere(Fixture::without_home, &register, &answers.to_string());
    let exported = || {
        let fixture = with_two_projects();
        fs::write(fixture.home().join("board.json"), "{}").unwrap();
        fixture
    };
    stopped_everywhere(exported, &["board", "--write"], "");
}
