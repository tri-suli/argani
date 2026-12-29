//! `project register`.

use super::*;

#[test]
fn tells_in_the_language_of_the_project_when_no_handover_was_saved() {
    let fixture = Fixture::without_home();
    let web = fixture.root.join("web");
    let missing = " Cara penyerahan tidak disimpan";
    let mut answers = api_answers();
    answers["language"] = json!("indonesian");

    let (_, without) = register(&fixture, &web, &answers);
    answers["handover"] = json!("none");
    let (_, with) = register(&fixture, &web, &answers);

    let texts = [without, with].map(|value| value["messages"][0]["text"].to_string());
    assert!(texts[0].contains(missing), "{}", texts[0]);
    assert!(
        texts[1].contains("Konfigurasi proyek api disimpan"),
        "{}",
        texts[1]
    );
    assert!(!texts[1].contains(missing), "{}", texts[1]);
}

// req: FR-BRD-001 AC 1
#[test]
fn creates_the_home_that_the_variable_names_when_it_registers_the_first_project() {
    let mut fixture = Fixture::without_home();
    let home = fixture.root.join("h");
    fixture
        .environment
        .push(("ARGANI_HOME", home.display().to_string()));

    let (exit, value) = register(&fixture, &fixture.root.join("web"), &api_answers());

    assert_eq!((exit, key(&value)), (0, "project-saved"), "{value}");
    assert_eq!(value["data"]["project"], "api");
    let mode = fs::metadata(&home).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let content = fs::read(home.join("home.json")).unwrap();
    let content: Value = serde_json::from_slice(&content).unwrap();
    assert_eq!(content["schemaVersion"], 1);
    assert!(home.join("projects").is_dir() && home.join("events").is_dir());
}

// req: FR-BRD-002 AC 1
#[test]
fn registers_the_real_path_of_a_linked_directory_and_writes_nothing_into_it() {
    let fixture = Fixture::without_home();
    let web = fixture.root.join("web");
    fs::write(web.join("main.rs"), "fn main() {}\n").unwrap();
    let link = fixture.root.join("link-web");
    symlink(&web, &link).unwrap();
    let answers = json!({"name": "web", "prefix": "WEB", "verifyCommand": "none"});

    let (exit, value) = register(&fixture, &link, &answers);

    assert_eq!(exit, 0, "{value}");
    let saved = project_json(&fixture.home(), "web");
    assert_eq!(saved["paths"], json!([web]));
    assert_eq!(saved["name"], "web");
    let entries: Vec<_> = fs::read_dir(&web).unwrap().flatten().collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(fs::read(web.join("main.rs")).unwrap(), b"fn main() {}\n");
}

// req: FR-BRD-002 AC 2
#[test]
fn adds_a_directory_to_the_project_of_the_name_and_changes_no_other_key() {
    let fixture = Fixture::new();
    let old = fixture.root.join("web-old");
    fs::create_dir(&old).unwrap();
    let before = project_json(&fixture.home(), "web");

    let (exit, value) = register(&fixture, &old, &json!({"name": "web"}));

    assert_eq!(exit, 0, "{value}");
    let mut expected = before;
    expected["paths"] = json!([fixture.root.join("web"), old]);
    assert_eq!(project_json(&fixture.home(), "web"), expected);
}

#[test]
fn updates_the_keys_that_are_sent_for_a_registered_directory() {
    let fixture = Fixture::new();
    let web = fixture.root.join("web");
    let answers = json!({"name": "web", "verifyCommand": "make", "language": null});

    let (exit, value) = register(&fixture, &web, &answers);

    assert_eq!(exit, 0, "{value}");
    let expected = json!({"schemaVersion": 1, "name": "web", "prefix": "WEB",
        "paths": [web], "verifyCommand": "make"});
    assert_eq!(project_json(&fixture.home(), "web"), expected);
    // The task keeps its code, so the prefix stays.
    let renamed = json!({"name": "web", "prefix": "WBS"});
    let (exit, value) = register(&fixture, &web, &renamed);
    assert_eq!(
        (exit, key(&value)),
        (1, "project-config-invalid"),
        "{value}"
    );
    assert_eq!(project_json(&fixture.home(), "web"), expected);
}

// req: FR-ARC-007 AC 3
#[test]
fn keeps_the_mode_of_the_configuration() {
    let fixture = Fixture::new();
    let file = fixture.home().join("projects/web/project.json");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    let answers = json!({"name": "web", "verifyCommand": "make"});

    let (exit, value) = register(&fixture, &fixture.root.join("web"), &answers);

    assert_eq!(exit, 0, "{value}");
    assert_eq!(
        project_json(&fixture.home(), "web")["verifyCommand"],
        "make"
    );
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o640);
}

// req: FR-BRD-002 AC 3
#[test]
fn refuses_a_directory_that_holds_the_argani_home() {
    let mut fixture = Fixture::new();
    let home = fixture.home().display().to_string();
    fixture.environment.push(("ARGANI_HOME", home));
    let before = data(&fixture);

    let (exit, value) = register(&fixture, &fixture.root, &api_answers());

    assert_eq!(
        (exit, key(&value)),
        (1, "project-config-invalid"),
        "{value}"
    );
    assert!(message(&value).contains(" paths"), "{value}");
    assert_eq!(data(&fixture), before);
}

#[test]
fn refuses_answers_that_project_json_does_not_take() {
    let fixture = Fixture::new();
    let api = fixture.root.join("api");
    fs::create_dir(&api).unwrap();
    let before = data(&fixture);
    let with = |extra: &str, content: Value| {
        let mut answers = api_answers();
        answers[extra] = content;
        answers
    };

    for (answers, named) in [
        (with("verifycommand", json!("x")), "verifyCommand"),
        (with("schemaVersion", json!(1)), "schemaVersion"),
        (with("paths", json!(["/"])), "paths"),
        (json!({"prefix": "API"}), "name"),
    ] {
        let (exit, value) = register(&fixture, &api, &answers);
        assert_eq!(
            (exit, key(&value)),
            (1, "project-config-invalid"),
            "{value}"
        );
        assert!(message(&value).contains(named), "{value}");
    }
    // Every violation in one line.
    let answers = with("acLimit", json!(0));
    let mut answers = answers;
    answers["checklists"] = json!(["human"]);
    let (_, value) = register(&fixture, &api, &answers);
    let line = message(&value).lines().next().unwrap_or_default();
    assert!(line.contains("acLimit") && line.contains("; "), "{line}");
    assert!(line.contains("checklists"), "{line}");
    assert_eq!(value["messages"].as_array().map(Vec::len), Some(1));
    // A directory of another project.
    let web = fixture.root.join("web");
    let (exit, value) = register(&fixture, &web, &api_answers());
    assert_eq!((exit, key(&value)), (3, "registry-inconsistent"), "{value}");
    for input in ["[]", "not json"] {
        usage(&fixture, &["project", "register"], input);
    }
    assert_eq!(data(&fixture), before);
}

#[test]
fn takes_a_project_file_that_cannot_be_used_as_an_environment_error() {
    let fixture = Fixture::new();
    let file = fixture.home().join("projects/web/project.json");
    let content = json!({"schemaVersion": 1, "name": "web", "prefix": 7, "paths": []});
    fs::write(&file, content.to_string()).unwrap();

    let (exit, value) = register(&fixture, &fixture.root.join("web"), &json!({"name": "web"}));

    assert_eq!(
        (exit, key(&value)),
        (3, "project-config-invalid"),
        "{value}"
    );
}

#[test]
fn says_who_holds_the_registry_when_it_waits_too_long() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.home().join("locks")).unwrap();
    let file = fixture.home().join("locks/registry.lock");
    let held = fs::File::create(&file).unwrap();
    held.lock().unwrap();

    let free = fixture.root.join("free");
    fs::create_dir(&free).unwrap();

    let (exit, value) = register(&fixture, &free, &api_answers());

    assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    assert!(
        message(&value).contains(&file.display().to_string()),
        "{value}"
    );
}

// req: FR-BRD-016 AC 10
#[test]
fn registers_in_a_home_that_holds_only_the_office_file() {
    let fixture = Fixture::without_home();
    fs::create_dir(fixture.home()).unwrap();
    fs::write(fixture.home().join("office.json"), "{}").unwrap();
    let before = fixture.files();
    let input = json!({"session_id": "s1", "cwd": fixture.root.join("web"),
        "tool_name": "Write",
        "tool_input": {"file_path": fixture.home().join("board.json"), "content": "x"}});

    let output = fixture.call(&["hook", "before-write"], input.to_string().as_bytes());

    assert!(text(&output.stdout).contains("\"deny\""), "{output:?}");
    // A damaged input makes a `hook-error` event.
    fixture.call(&["hook", "before-write"], b"{");

    assert!(!fixture.home().join("events").exists());
    assert_eq!(data(&fixture), before);
    let (exit, value) = register(&fixture, &fixture.root.join("web"), &api_answers());
    assert_eq!(exit, 0, "{value}");
    assert!(fixture.home().join("home.json").is_file());
}

// req: FR-BRD-024 AC 2, FR-BRD-024 AC 3
#[test]
fn leaves_the_data_of_an_old_home_alone_until_it_is_renamed() {
    let fixture = Fixture::without_home();
    let events = fixture.home().join("events");
    fs::create_dir_all(&events).unwrap();
    fs::write(events.join("2025-01-01.jsonl"), "old\n").unwrap();
    let before = fixture.files();
    let web = fixture.root.join("web");

    let (exit, value) = register(&fixture, &web, &api_answers());

    assert_eq!((exit, key(&value)), (3, "home-legacy-data"), "{value}");
    assert_eq!(data(&fixture), before);
    let renamed = fixture.root.join(".argani-old");
    fs::rename(fixture.home(), &renamed).unwrap();
    let (exit, value) = register(&fixture, &web, &api_answers());
    assert_eq!(exit, 0, "{value}");
    assert!(fixture.home().join("home.json").is_file());
    let old = fs::read(renamed.join("events/2025-01-01.jsonl")).unwrap();
    assert_eq!(old, b"old\n");
    assert_eq!(fs::read_dir(&renamed).unwrap().count(), 1);
}

/// Another project, `api`, whose `project.json` holds `content`.
fn damaged_api(fixture: &Fixture, content: &str) -> PathBuf {
    fs::create_dir_all(fixture.root.join("api")).unwrap();
    fixture.project("api", "API", &fixture.root.join("api"));
    let file = fixture.home().join("projects/api/project.json");
    fs::write(&file, content).unwrap();
    file
}

#[test]
fn gives_no_directory_and_no_prefix_away_while_a_project_cannot_be_read() {
    for (content, expected) in [
        ("{", "project-config-invalid"),
        ("{\"schemaVersion\":2}", "home-schema-newer"),
    ] {
        let fixture = Fixture::new();
        let free = fixture.root.join("free");
        fs::create_dir(&free).unwrap();
        let web = fixture.root.join("web");
        // A project without tasks, whose prefix may change.
        fixture.project("doc", "DOC", &fixture.root.join("doc"));
        fs::create_dir(fixture.root.join("doc")).unwrap();
        let file = damaged_api(&fixture, content);
        let before = data(&fixture);
        let new = json!({"name": "new", "prefix": "API", "verifyCommand": "none"});
        let doc = fixture.root.join("doc");

        for (directory, answers) in [
            (&fixture.root.join("api"), new),
            (&free, json!({"name": "web"})),
            (&doc, json!({"name": "doc", "prefix": "API"})),
        ] {
            let (exit, value) = register(&fixture, directory, &answers);
            assert_eq!((exit, key(&value)), (3, expected), "{answers}: {value}");
            assert!(
                message(&value).contains(&file.display().to_string()),
                "{value}"
            );
        }
        assert_eq!(data(&fixture), before);
        let update = json!({"name": "web", "verifyCommand": "make"});
        assert_eq!(register(&fixture, &web, &update).0, 0);
    }
}

#[test]
fn says_why_the_project_of_the_name_cannot_be_read() {
    let states = [
        ("{", "project-config-invalid"),
        ("{\"name\":\"api\"}", "project-config-invalid"),
        ("{\"schemaVersion\":2}", "home-schema-newer"),
        ("", "project-config-invalid"),
    ];
    for (content, expected) in states {
        let fixture = Fixture::new();
        let file = damaged_api(&fixture, content);
        // The last state: a file that cannot be opened.
        if content.is_empty() {
            fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        }
        for answers in [api_answers(), json!({"name": "api"})] {
            let (exit, value) = register(&fixture, &fixture.root.join("api"), &answers);
            assert_eq!((exit, key(&value)), (3, expected), "{content}: {value}");
            assert!(!message(&value).contains("verifyCommand"), "{value}");
        }
    }
}

#[test]
fn refuses_a_file_as_the_directory_of_a_project() {
    let fixture = Fixture::new();
    let file = fixture.root.join("notes.txt");
    fs::write(&file, "x").unwrap();
    let before = data(&fixture);

    for answers in [api_answers(), json!({"name": "web"})] {
        let (exit, value) = register(&fixture, &file, &answers);

        assert_eq!(
            (exit, key(&value)),
            (1, "project-config-invalid"),
            "{value}"
        );
        assert!(
            message(&value).contains(&file.display().to_string()),
            "{value}"
        );
    }
    assert_eq!(data(&fixture), before);
}

#[test]
fn creates_no_home_for_a_registration_that_is_refused() {
    let fixture = Fixture::without_home();
    let web = fixture.root.join("web");
    let mut answers = api_answers();
    answers["acLimit"] = json!(0);

    for (directory, answers) in [(&web, answers), (&fixture.root, api_answers())] {
        assert_eq!(register(&fixture, directory, &answers).0, 1);

        for entry in ["home.json", "projects", "events"] {
            assert!(!fixture.home().join(entry).exists(), "{entry}");
        }
    }
}

#[test]
fn says_that_a_name_is_taken_when_a_new_directory_comes_with_answers() {
    let fixture = Fixture::new();
    let old = fixture.root.join("web-old");
    fs::create_dir(&old).unwrap();
    let before = data(&fixture);
    let answers = json!({"name": "web", "prefix": "OLD", "verifyCommand": "none"});

    let (exit, value) = register(&fixture, &old, &answers);

    assert_eq!(
        (exit, key(&value)),
        (1, "project-config-invalid"),
        "{value}"
    );
    let line = message(&value).lines().next().unwrap_or_default();
    assert!(line.contains(" name: ") && line.contains("web"), "{line}");
    assert!(!line.contains("prefix"), "{line}");
    assert_eq!(data(&fixture), before);
}

#[test]
fn names_no_missing_project_file_for_a_name_that_cannot_be_used() {
    let fixture = Fixture::new();

    for name in ["", "Not A Name"] {
        let answers = json!({"name": name, "prefix": "API", "verifyCommand": "none"});
        let (_, value) = register(&fixture, &fixture.root.join("web"), &answers);

        let projects = fixture.home().join("projects").display().to_string();
        let shown = message(&value);
        assert!(shown.contains(&projects), "{shown}");
        assert!(!shown.contains("project.json"), "{shown}");
    }
}

#[test]
fn does_not_take_a_directory_that_two_projects_claim_for_a_new_one() {
    let fixture = Fixture::new();
    let web = fixture.root.join("web");
    fixture.project("api", "API", &web);
    // Taken for a new directory, these would be refused for the name instead.
    let answers = json!({"name": "web", "verifyCommand": "make"});

    let (exit, value) = register(&fixture, &web, &answers);

    assert_eq!((exit, key(&value)), (3, "registry-inconsistent"), "{value}");
}

#[test]
fn takes_no_other_key_with_a_new_directory_of_a_project() {
    let fixture = Fixture::new();
    let old = fixture.root.join("web-old");
    fs::create_dir(&old).unwrap();
    let before = data(&fixture);

    for extra in ["verifyCommand", "acLimit"] {
        let (exit, value) = register(&fixture, &old, &json!({"name": "web", extra: "make"}));

        assert_eq!(
            (exit, key(&value)),
            (1, "project-config-invalid"),
            "{value}"
        );
        let line = message(&value).lines().next().unwrap_or_default();
        assert!(line.contains(extra), "{line}");
    }
    assert_eq!(data(&fixture), before);
}

// req: FR-BRD-005 AC 1
#[test]
fn writes_only_the_keys_that_were_answered() {
    let fixture = Fixture::new();
    let api = fixture.root.join("api");
    fs::create_dir(&api).unwrap();
    let mut answers = api_answers();
    answers["handover"] = json!("none");

    let (exit, value) = register(&fixture, &api, &answers);

    assert_eq!(exit, 0, "{value}");
    let written = project_json(&fixture.home(), "api");
    let keys: Vec<&str> = written
        .as_object()
        .into_iter()
        .flatten()
        .map(|(key, _)| key.as_str())
        .collect();
    let expected = [
        "handover",
        "name",
        "paths",
        "prefix",
        "schemaVersion",
        "verifyCommand",
    ];
    assert_eq!(keys, expected, "{written}");
}

/// The files of an Argani home of before 1.0.0.
const OLD_FILES: [(&str, &str); 4] = [
    ("projects/web/tasks/contact/request.md", "Add a page\n"),
    ("projects/web/tasks/contact/answers.md", "- yes\n"),
    ("projects/web/tasks/contact/mr.md", "# MR\n"),
    (
        "projects/web/tasks/contact/history.jsonl",
        "{\"state\":1}\n",
    ),
];

// req: FR-BRD-024 AC 1
#[test]
fn stops_every_subcommand_on_the_home_of_an_old_argani() {
    let fixture = Fixture::without_home();
    for (name, content) in OLD_FILES {
        let file = fixture.home().join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    let before = fixture.files();
    let home = fixture.home().display().to_string();

    let exports: [(Vec<&str>, &str); 2] =
        [(vec!["board", "--write"], ""), (vec!["board", "--all"], "")];
    for (arguments, input) in every_subcommand().into_iter().chain(exports) {
        let (exit, value) = fixture.json(&arguments, input);
        assert_eq!(
            (exit, key(&value)),
            (3, "home-legacy-data"),
            "{arguments:?}: {value}"
        );
        let renamed = format!("(for example to {home}-old)");
        let shown = message(&value);
        assert!(shown.contains("Rename that folder yourself"), "{shown}");
        assert!(shown.contains(&renamed), "{shown}");
    }
    assert_eq!(data(&fixture), before);
}

#[test]
fn refuses_a_full_model_identifier_that_the_board_does_not_judge() {
    let fixture = Fixture::new();
    let api = fixture.root.join("api");
    fs::create_dir(&api).unwrap();
    let models = json!({"builder": "claude-opus-4-1"});
    let mut answers = api_answers();
    answers["agentModels"] = models.clone();
    let before = data(&fixture);

    let (exit, value) = register(&fixture, &api, &answers);

    assert_eq!(
        (exit, key(&value)),
        (1, "project-config-invalid"),
        "{value}"
    );
    assert!(message(&value).contains("agentModels"), "{value}");
    assert_eq!(data(&fixture), before);

    // The same name, written by hand, is for the factory to judge.
    let mut saved = project_json(&fixture.home(), "web");
    saved["agentModels"] = models;
    let file = fixture.home().join("projects/web/project.json");
    fs::write(file, saved.to_string()).unwrap();
    let (exit, value) = fixture.json(&["board"], "");
    assert_eq!((exit, &value["messages"]), (0, &json!([])), "{value}");
}
