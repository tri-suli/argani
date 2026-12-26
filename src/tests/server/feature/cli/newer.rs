//! Every file with a `schemaVersion` against every action that writes: a file of a newer version
//! is neither taken for a damaged one nor overwritten (PRD-05 section 10.2).

use super::cli_actions::*;
use super::cli_command::done_task;
use super::*;

const PROJECT: &str = "projects/web/project.json";
const TASK: &str = "projects/web/tasks/12-contact/task.json";
const ORIGIN: &str = "projects/web/tasks/07-old/task.json";
const CLAIM: &str = "projects/web/claims/12.json";
const SNAPSHOT: &str = "projects/web/snapshot.json";
const MANIFEST: &str = "projects/web/snapshot/manifest.json";
const BOARD: &str = "board.json";
const LEDGER: &str = "ledger.jsonl";

#[derive(Clone, Copy, PartialEq)]
enum Action {
    Sync,
    Approve,
    CreateSnapshot,
    Cancel,
    AnswerCancel,
    AnswerDone,
    AnswerNote,
    Revise,
    Rework,
    Link,
    Split,
    TimeLimit,
    RecordLink,
    ExportBoard,
    Register,
}

use Action::*;

const ACTIONS: [Action; 15] = [
    Sync,
    Approve,
    CreateSnapshot,
    Cancel,
    AnswerCancel,
    AnswerDone,
    AnswerNote,
    Revise,
    Rework,
    Link,
    Split,
    TimeLimit,
    RecordLink,
    ExportBoard,
    Register,
];

/// Whether `action` has to stop when `file` is of a newer version.
fn stops(file: &str, action: Action) -> bool {
    let of_the_task = !matches!(action, ExportBoard | Register);
    match file {
        "home.json" => true,
        // The board shows the project with a warning; a new directory needs every project.
        PROJECT => action != ExportBoard,
        TASK | CLAIM => of_the_task,
        ORIGIN => matches!(action, Link | RecordLink | Split),
        SNAPSHOT | MANIFEST => {
            matches!(action, CreateSnapshot | Cancel | AnswerCancel | AnswerDone)
        }
        BOARD => action == ExportBoard,
        // Each line has its own version, and a line is only ever added.
        LEDGER => false,
        _ => false,
    }
}

/// `WEB-12` with its spec approved, its snapshot, and a claim of this session; `WEB-7` is Done.
/// What `action` needs on top is added.
fn prepared(action: Action) -> Fixture {
    let fixture = task_fixture();
    specified(&fixture, true);
    done_task(&fixture, "07-old");
    let data = read(&fixture, "task.json");
    fs::write(fixture.home().join(ORIGIN), data).unwrap();
    claim(&fixture, SESSION);
    let snapshot = ["task", "create-snapshot", "WEB-12", "--session", SESSION];
    for arguments in [&snapshot[..], &["board", "--write"]] {
        let (exit, value) = fixture.json(arguments, "");
        assert_eq!(exit, 0, "{arguments:?}: {value}");
    }
    let waits = |reason: &str| {
        let entry = format!(
            "# Needs human: a\n\n## Visit 1\nReason: {reason}\nStage: needs-review\nRound: 1\n\
             Asked: 2026-03-01T09:00:00Z\nSource: verification.md\nQuestion: a?\n\n"
        );
        put(&fixture, "needs-human.md", &entry);
    };
    match action {
        Approve => {
            let spec = fixture_file("spec/valid-contact-page.md");
            put(&fixture, "spec.md", &spec);
        }
        AnswerCancel | AnswerNote => waits("returns-used-up"),
        AnswerDone => waits("handover-uncertain"),
        Rework => {
            for (name, content) in [
                ("checklists.md", "# Checklists: round 1\n- code\n"),
                ("change.diff", "diff\n"),
                ("spec-before.md", "x\n"),
            ] {
                put(&fixture, &format!("review/round-1/{name}"), content);
            }
        }
        _ => {}
    }
    fixture
}

fn perform(fixture: &Fixture, action: Action) -> (i32, Value) {
    let session = ["WEB-12", "--session", SESSION];
    let factory = |name| [&["factory", name][..], &session].concat();
    let command = vec!["task", "command", "--from-skill"];
    let (arguments, input) = match action {
        Sync => (vec!["task", "sync", "WEB-12"], ""),
        Approve => (
            [&["task", "approve", "WEB-12", "spec"][..], &session[1..]].concat(),
            "",
        ),
        CreateSnapshot => ([&["task", "create-snapshot"][..], &session].concat(), ""),
        Cancel => (command, "cancel WEB-12"),
        AnswerCancel => (command, "answer WEB-12 CANCEL"),
        AnswerDone => (command, "answer WEB-12 Q1: DONE"),
        AnswerNote => (command, "answer WEB-12 Q1: note"),
        Revise => (
            [&command[..], &["--revise-target", "spec"]].concat(),
            "revise WEB-12 shorter",
        ),
        Rework => (command, "rework WEB-12 wrong colour"),
        Link => (command, "link WEB-12 --to WEB-7 --type fix"),
        Split => (
            factory("split"),
            r#"{"parts":[{"index":2,"description":"Export","reason":"ac-limit","after":[]}]}"#,
        ),
        TimeLimit => (factory("time-limit"), r#"{"limit":"90m","reason":"x"}"#),
        RecordLink => (
            factory("record-link"),
            r#"{"code":"WEB-7","kind":"fix","reason":"x"}"#,
        ),
        ExportBoard => (vec!["board", "--write"], ""),
        Register => {
            let directory = fixture.root.join("web-old");
            fs::create_dir_all(&directory).unwrap();
            let output = fixture
                .command(&["project", "register"])
                .current_dir(directory)
                .spawn()
                .and_then(|mut child| {
                    child
                        .stdin
                        .take()
                        .unwrap()
                        .write_all(br#"{"name":"web"}"#)?;
                    child.wait_with_output()
                });
            return line(&output.unwrap());
        }
    };
    fixture.json(&arguments, input)
}

/// Every file of the home but the event log and the lock files.
fn kept(fixture: &Fixture) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = fixture.files();
    let home = fixture.home();
    files.retain(|path, _| {
        !path.starts_with(home.join("events")) && !path.starts_with(home.join("locks"))
    });
    files
}

fn make_newer(fixture: &Fixture, file: &str) {
    let path = fixture.home().join(file);
    let content = fs::read_to_string(&path).unwrap_or_default();
    let newer = if file == LEDGER {
        format!("{content}{{\"schemaVersion\":2}}\n")
    } else {
        let mut document: Value = serde_json::from_str(&content).expect(file);
        document["schemaVersion"] = json!(2);
        document.to_string()
    };
    fs::write(path, newer).unwrap();
}

#[test]
fn performs_every_action_of_the_table_on_files_of_this_version() {
    for action in ACTIONS {
        let fixture = prepared(action);

        let (exit, value) = perform(&fixture, action);

        assert_eq!(exit, 0, "{}: {value}", action as u8);
    }
}

#[test]
fn stops_every_action_that_a_file_of_a_newer_version_concerns_and_keeps_that_file() {
    let files = [
        "home.json",
        PROJECT,
        TASK,
        ORIGIN,
        CLAIM,
        SNAPSHOT,
        MANIFEST,
        BOARD,
        LEDGER,
    ];
    let mut wrong = Vec::new();
    for file in files {
        for action in ACTIONS {
            let fixture = prepared(action);
            make_newer(&fixture, file);
            let before = kept(&fixture);

            let (exit, value) = perform(&fixture, action);

            let after = kept(&fixture);
            let changed: Vec<&PathBuf> = before
                .keys()
                .chain(after.keys())
                .filter(|path| before.get(*path) != after.get(*path))
                .collect();
            let home = fixture.home();
            let right = if stops(file, action) {
                key(&value) == "home-schema-newer" && exit == 3 && changed.is_empty()
            } else {
                // The snapshot stays byte for byte, the newer file in any case.
                let snapshot = home.join("projects/web/snapshot");
                let added_to =
                    |path: &PathBuf| file == LEDGER && after[path].starts_with(&before[path]);
                exit == 0
                    && !changed.iter().any(|path| {
                        **path == home.join(file) && !added_to(path)
                            || [SNAPSHOT, MANIFEST].contains(&file)
                                && (path.starts_with(&snapshot) || **path == home.join(SNAPSHOT))
                    })
            };
            if !right {
                let action = action as u8;
                wrong.push(format!(
                    "{file} x {action}: exit {exit} {} {changed:?}",
                    key(&value)
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Outside the table: what finds the project by a directory and not by the code of a task.
#[test]
fn names_the_newer_project_of_a_directory_and_still_shows_it_on_the_board() {
    let fixture = prepared(Sync);
    make_newer(&fixture, PROJECT);

    let (exit, value) = fixture.json(&["task", "sync", "contact"], "");
    assert_eq!((exit, key(&value)), (3, "home-schema-newer"), "{value}");
    let (exit, value) = fixture.json(&["board"], "");
    assert_eq!(exit, 0, "{value}");
    let projects = value["data"]["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 1, "{value}");
    assert_eq!(projects[0]["name"], "web", "{value}");
    assert_eq!(projects[0]["error"]["key"], "home-schema-newer", "{value}");
}

/// Otherwise the slug would name a task of the project around it.
#[test]
fn never_reaches_a_task_of_the_project_around_a_newer_one() {
    let fixture = prepared(Sync);
    let web = fixture.root.join("web");
    for folder in ["api/src", "other"] {
        fs::create_dir_all(web.join(folder)).unwrap();
    }
    let api = fixture.home().join("projects/api");
    fs::create_dir_all(&api).unwrap();
    let project = json!({"schemaVersion": 2, "name": "api", "prefix": "API",
        "paths": [web.join("api")]});
    fs::write(api.join("project.json"), project.to_string()).unwrap();
    let before = data(&fixture);
    let run = |folder: &str, arguments: &[&str], input: &str| {
        let mut command = fixture.command(arguments);
        let mut child = command.current_dir(web.join(folder)).spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        stdin.write_all(input.as_bytes()).unwrap();
        drop(stdin);
        line(&child.wait_with_output().unwrap())
    };
    let command: &[&str] = &["task", "command", "--from-skill"];

    for (arguments, input) in [
        (command, "cancel contact\n"),
        (command, "rework contact note\n"),
        (&["task", "sync", "contact"], ""),
        (&["task", "approve", "contact", "spec"], ""),
    ] {
        let (exit, value) = run("api/src", arguments, input);
        assert_eq!(
            (exit, key(&value)),
            (3, "home-schema-newer"),
            "{arguments:?} {input}: {value}"
        );
    }
    assert_eq!(data(&fixture), before);
    // Beside the newer project the slug does name the task.
    let (exit, value) = run("other", command, "cancel contact\n");
    assert_eq!((exit, key(&value)), (0, "task-cancelled"), "{value}");
}
