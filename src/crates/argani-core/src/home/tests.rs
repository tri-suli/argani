//! What every operation of the home reports when the file system refuses it.

#[cfg(target_os = "linux")]
use std::ffi::OsStr;
use std::fs;
#[cfg(target_os = "linux")]
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use argani_messages::key;
use argani_platform::lock::LockError;
use serde_json::{Map, Value, json};

use super::error::at;
use super::testing::{directory, holder, home, locks, register};
use super::*;

/// A home with project `web`, task `WEB-1`, and the registered directory.
fn web() -> (tempfile::TempDir, ArganiHome, PathBuf) {
    let (folder, home) = home();
    let directory = directory(folder.path(), "web");
    register(&home, "web", "WEB", &directory, json!({})).unwrap();
    create(&home, &directory, &directory, "a").unwrap();
    (folder, home, directory)
}

fn create(home: &ArganiHome, working: &Path, root: &Path, text: &str) -> Result<FoundTask> {
    let locks = locks(home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    let new = NewTask {
        request: text,
        working_directory: working,
        project_root: root,
        link: NewLink::None,
    };
    tasks.prepare(&new)?.publish().map(|(task, _)| task)
}

fn split(home: &ArganiHome, directory: &Path, description: &str) -> Result<SplitTasks> {
    let locks = locks(home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    let part = SplitPart {
        index: 2,
        description: description.to_owned(),
        reason: SplitReason::AcLimit,
        after: Vec::new(),
    };
    let origin = TaskCode::parse("WEB-1").unwrap();
    tasks.create_parts(&origin, &[part], directory, directory, &|_| false)
}

fn mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn refused<T>(result: Result<T>) -> bool {
    matches!(result, Err(Error::Io { .. }))
}

fn changes(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap()
}

#[test]
fn reports_a_projects_folder_that_cannot_be_read() {
    let (_folder, home, directory) = web();
    let projects = home.root().join("projects");
    let web = home.project("web").unwrap();
    let locks = locks(&home);
    mode(&projects, 0o000);

    assert!(refused(home.projects()));
    assert!(refused(home.project("web")));
    assert!(refused(home.resolve(&directory)));
    assert!(refused(home.prefix_candidate("web")));
    assert!(refused(home.unregistered_related(&web)));
    assert!(refused(home.find_task("WEB-1", None)));
    assert!(refused(home.find_task("a", Some("web"))));
    assert!(refused(home.lock_tasks(&locks, &holder(), "web")));
    assert!(refused(home.add_directory(
        &locks,
        &holder(),
        "web",
        &directory
    )));
    let update = changes(json!({"acLimit": 3}));
    assert!(refused(home.update_project(
        &locks,
        &holder(),
        "web",
        update
    )));
    let settings = Map::new();
    assert!(refused(home.register_project(
        &locks,
        &holder(),
        "api",
        "API",
        &directory,
        settings
    )));
    mode(&projects, 0o700);
}

#[test]
fn reports_a_tasks_folder_that_cannot_be_read() {
    let (_folder, home, directory) = web();
    let tasks = home.tasks_folder("web");
    let project = home.project("web").unwrap();
    let origin = TaskCode::parse("WEB-1").unwrap();
    mode(&tasks, 0o000);

    assert!(refused(home.task_folders("web")));
    assert!(refused(home.find_task("WEB-1", None)));
    assert!(refused(home.find_task("a", Some("web"))));
    assert!(refused(
        home.check_origin(&project, &origin, None, &|_| true)
    ));
    assert!(refused(home.number_parts("web", &origin, &[])));
    assert!(refused(create(&home, &directory, &directory, "b")));
    assert!(refused(split(&home, &directory, "b")));
    let update = changes(json!({"prefix": "WBS"}));
    assert!(refused(home.update_project(
        &locks(&home),
        &holder(),
        "web",
        update
    )));
    mode(&tasks, 0o700);
}

#[test]
fn reports_folders_that_cannot_be_written() {
    let (folder, home, _directory) = web();
    let other = directory(folder.path(), "api");
    let projects = home.root().join("projects");
    mode(&projects, 0o500);
    assert!(refused(register(&home, "api", "API", &other, json!({}))));
    mode(&projects, 0o700);

    register(&home, "api", "API", &other, json!({})).unwrap();
    let project = home.project_folder("api");
    let held = locks(&home);
    let tasks = home.lock_tasks(&held, &holder(), "api").unwrap();
    mode(&project, 0o500);
    let new = NewTask {
        request: "a",
        working_directory: &other,
        project_root: &other,
        link: NewLink::None,
    };
    assert!(matches!(tasks.prepare(&new), Err(Error::Io { .. })));
    mode(&project, 0o700);
}

#[test]
fn reports_a_final_folder_name_that_a_file_has() {
    let (_folder, home, directory) = web();
    fs::write(home.tasks_folder("web").join("02-b"), "").unwrap();

    assert!(refused(create(&home, &directory, &directory, "b")));
    fs::write(home.tasks_folder("web").join("03-c"), "").unwrap();
    assert!(refused(split(&home, &directory, "c")));
}

// Only Linux allows a name that is not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn reports_paths_that_the_files_cannot_hold() {
    let (folder, home, directory) = web();
    let odd = folder.path().join(OsStr::from_bytes(b"odd\xff"));
    fs::create_dir(&odd).unwrap();

    assert!(refused(create(&home, &odd, &directory, "b")));
    assert!(refused(create(&home, &directory, &odd, "b")));
}

#[test]
fn reports_a_ledger_that_cannot_be_read() {
    let (_folder, home, directory) = web();
    fs::remove_file(home.ledger_file()).unwrap();
    fs::create_dir(home.ledger_file()).unwrap();

    assert!(refused(create(&home, &directory, &directory, "b")));
    let update = changes(json!({"prefix": "WBS"}));
    assert!(refused(home.update_project(
        &locks(&home),
        &holder(),
        "web",
        update
    )));
}

#[test]
fn reports_locks_that_cannot_be_taken() {
    let (folder, home, directory) = web();
    let other = super::testing::directory(folder.path(), "api");
    let locks = locks(&home);
    let path = home.root().join("locks");
    fs::remove_dir_all(&path).unwrap();
    fs::write(&path, "").unwrap();
    let locked = |error: Option<Error>| matches!(error, Some(Error::Lock(LockError::Io { .. })));

    let settings = Map::new();
    let register = home.register_project(&locks, &holder(), "api", "API", &other, settings);
    assert!(locked(register.err()));
    assert!(locked(
        home.add_directory(&locks, &holder(), "web", &directory)
            .err()
    ));
    for update in [json!({"acLimit": 3}), json!({"prefix": "WBS"})] {
        let refused = home.update_project(&locks, &holder(), "web", changes(update));
        assert!(locked(refused.err()));
    }
    assert!(locked(home.lock_tasks(&locks, &holder(), "web").err()));
}

#[test]
fn reports_a_home_that_cannot_be_completed() {
    let folder = tempfile::tempdir().unwrap();
    let locks_ = |home: &ArganiHome| locks(home);
    let home = ArganiHome::locate(Some(folder.path().join("in/argani").as_os_str()), None).unwrap();
    fs::create_dir(folder.path().join("in")).unwrap();
    mode(&folder.path().join("in"), 0o500);

    assert!(refused(home.ensure()));
    assert!(refused(home.ensure_before_runtime_files()));
    let directory = folder.path().join("web");
    fs::create_dir(&directory).unwrap();
    // Settings that are taken: a refused registration never gets as far as the home.
    let settings = changes(json!({"verifyCommand": "none"}));
    let register = home.register_project(
        &locks_(&home),
        &holder(),
        "api",
        "API",
        &directory,
        settings,
    );
    assert!(refused(register));
    assert!(refused(home.lock_tasks(&locks_(&home), &holder(), "web")));
    mode(&folder.path().join("in"), 0o700);
}

#[test]
fn ignores_folders_that_are_not_parts_of_the_origin() {
    let (_folder, home, directory) = web();
    let created = split(&home, &directory, "b").unwrap();
    fs::create_dir(home.tasks_folder("web").join("junk")).unwrap();
    let path = created.tasks[0].folder.join("task.json");
    let mut data = TaskData::read(&created.tasks[0].folder, &created.tasks[0].code).unwrap();
    data.split_index = None;
    fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
    let origin = TaskCode::parse("WEB-1").unwrap();

    assert_eq!(home.number_parts("web", &origin, &[]).unwrap(), []);
    // The description is the same, so the part is still recognised.
    assert!(split(&home, &directory, "b").unwrap().tasks.is_empty());
}

#[test]
fn refuses_to_register_a_document_that_is_too_deep() {
    let (folder, home, _directory) = web();
    let other = directory(folder.path(), "api");
    let deep = (0..20).fold(json!(1), |inner, _| json!([inner]));

    let refused = register(&home, "api", "API", &other, json!({"snapshotIgnore": deep}));

    assert!(
        matches!(refused, Err(Error::ConfigInvalid { .. })),
        "{refused:?}"
    );
    assert!(!home.project_folder("api").exists());
}

#[test]
fn keeps_a_prefix_that_the_ledger_has_for_another_project() {
    let (folder, home, _directory) = web();
    let other = directory(folder.path(), "api");
    register(&home, "api", "API", &other, json!({})).unwrap();
    let entry = "{\"kind\":\"task-number\",\"prefix\":\"api\",\"project\":\"gone\",\"number\":1}\n";
    fs::write(home.ledger_file(), entry).unwrap();

    let update = changes(json!({"prefix": "APX"}));
    let refused = home.update_project(&locks(&home), &holder(), "api", update);

    assert!(
        matches!(refused, Err(Error::ConfigInvalid { .. })),
        "{refused:?}"
    );
}

#[test]
fn finds_nothing_by_an_empty_word_in_a_folder_with_a_wrong_name() {
    let (_folder, home, _directory) = web();
    fs::create_dir(home.tasks_folder("web").join("junk")).unwrap();

    let found = home.find_task("", Some("web"));

    assert!(
        matches!(found, Err(Error::TaskNotFound { .. })),
        "{found:?}"
    );
}

#[test]
fn names_the_catalog_entry_of_every_error() {
    let (home, path, code) = (PathBuf::new(), PathBuf::new(), TaskCode::parse("WEB-1"));
    let task = code.unwrap();
    let io = || std::io::Error::from(std::io::ErrorKind::Other);
    let text = String::new;
    let cases = [
        (
            Error::ArganiHomeInvalid { value: text() },
            Some(key::ARGANI_HOME_INVALID),
        ),
        (
            Error::ArganiHomeNotDirectory { home: home.clone() },
            Some(key::ARGANI_HOME_NOT_DIRECTORY),
        ),
        (
            Error::HomeFileInvalid {
                home: home.clone(),
                problem: key::HOME_FILE_INVALID,
            },
            Some(key::HOME_FILE_INVALID),
        ),
        (
            Error::HomeSchemaNewer {
                file: path.clone(),
                found: 2,
            },
            Some(key::HOME_SCHEMA_NEWER),
        ),
        (
            Error::HomeLegacyData { home: home.clone() },
            Some(key::HOME_LEGACY_DATA),
        ),
        (
            Error::ConfigInvalid {
                unreadable: true,
                project: text(),
                file: path.clone(),
                violations: Vec::new(),
            },
            Some(key::PROJECT_CONFIG_INVALID),
        ),
        (
            Error::RegistryInconsistent {
                home,
                problem: RegistryProblem::ProjectWithoutFile(text()),
            },
            Some(key::REGISTRY_INCONSISTENT),
        ),
        (
            Error::ProjectNotRegistered {
                directory: path.clone(),
                unreadable: Vec::new(),
            },
            Some(key::PROJECT_NOT_REGISTERED),
        ),
        (
            Error::TaskNotFound { task: text() },
            Some(key::TASK_NOT_FOUND),
        ),
        (
            Error::TaskExists {
                task: task.clone(),
                slug: text(),
            },
            Some(key::TASK_EXISTS),
        ),
        (Error::SlugNotDerivable, Some(key::SLUG_NOT_DERIVABLE)),
        (
            Error::FixesOriginInvalid { task: task.clone() },
            Some(key::FIXES_ORIGIN_INVALID),
        ),
        (
            Error::TaskDataInvalid {
                task: task.clone(),
                file: path.clone(),
            },
            Some(key::TASK_DATA_INVALID),
        ),
        (
            Error::TaskLinkExists { origin: text() },
            Some(key::TASK_LINK_EXISTS),
        ),
        (Error::TaskLinkNotFound, Some(key::TASK_LINK_NOT_FOUND)),
        (
            Error::SplitReportInvalid {
                task: task.clone(),
                index: 2,
            },
            None,
        ),
        (
            Error::SplitSlugShared {
                task: task.clone(),
                slug: text(),
                parts: [2, 3],
            },
            None,
        ),
        (
            Error::TaskLinkRejected { origin: text() },
            Some(key::TASK_LINK_REJECTED),
        ),
        (
            Error::SplitOrderCycle {
                task,
                cycle: Vec::new(),
            },
            Some(key::SPLIT_ORDER_CYCLE),
        ),
        (
            Error::LedgerUnwritable {
                file: path.clone(),
                source: io(),
            },
            Some(key::LEDGER_UNWRITABLE),
        ),
        (
            Error::Lock(LockError::Io {
                path: path.clone(),
                source: io(),
            }),
            None,
        ),
        (at(&path)(io()), None),
        (
            Error::TaskBusy {
                task: code_of("WEB-1"),
                claimed_at: std::time::UNIX_EPOCH.into(),
                last_activity: std::time::UNIX_EPOCH.into(),
            },
            Some(key::TASK_BUSY),
        ),
        (
            Error::TaskTakenOver {
                task: code_of("WEB-1"),
                time: std::time::UNIX_EPOCH.into(),
            },
            Some(key::TASK_TAKEN_OVER),
        ),
        (
            Error::TaskNotClaimed {
                task: code_of("WEB-1"),
            },
            None,
        ),
        (
            Error::SubagentLimitReached { run: 1, count: 3 },
            Some(key::SUBAGENT_LIMIT_REACHED),
        ),
    ];

    for (error, expected) in cases {
        assert_eq!(error.key(), expected, "{error:?}");
    }
}

#[test]
fn leaves_a_home_it_may_not_write_alone() {
    let (folder, home, _directory) = web();
    let other = directory(folder.path(), "extra");
    let file = home.root().join("home.json");
    let states = [
        (Some("{\"schemaVersion\":2}"), key::HOME_SCHEMA_NEWER),
        (Some("{"), key::HOME_FILE_INVALID),
        (None, key::HOME_LEGACY_DATA),
    ];
    for (content, expected) in states {
        match content {
            Some(content) => fs::write(&file, content).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }
        let before = super::testing::tree(home.root());
        let held = locks(&home);

        let refusals = [
            home.add_directory(&held, &holder(), "web", &other).err(),
            home.update_project(&held, &holder(), "web", changes(json!({"acLimit": 3})))
                .err(),
        ];

        for refusal in refusals {
            assert_eq!(refusal.and_then(|e| e.key()), Some(expected));
        }
        assert_eq!(super::testing::tree(home.root()), before);
    }
}

#[test]
fn does_not_take_data_it_cannot_list_for_no_data() {
    let (_folder, home, _directory) = web();
    fs::remove_file(home.root().join("home.json")).unwrap();
    let projects = home.root().join("projects");
    mode(&projects, 0o000);

    let ensured = home.ensure();

    mode(&projects, 0o700);
    assert!(refused(ensured));
    assert!(!home.root().join("home.json").exists());
}

#[test]
fn stops_at_the_last_number_before_writing_anything() {
    let (_folder, home, directory) = web();
    let entry = format!(
        "{{\"kind\":\"task-number\",\"prefix\":\"WEB\",\"project\":\"web\",\"number\":{}}}\n",
        u64::MAX
    );
    fs::write(home.ledger_file(), &entry).unwrap();

    assert!(refused(create(&home, &directory, &directory, "b")));

    assert_eq!(fs::read_to_string(home.ledger_file()).unwrap(), entry);
    assert_eq!(home.task_folders("web").unwrap().len(), 1);
}

// Only Linux allows a name that is not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn refuses_to_register_a_directory_that_text_cannot_name() {
    let (folder, home, _directory) = web();
    let odd = folder.path().join(OsStr::from_bytes(b"api\xff"));
    fs::create_dir(&odd).unwrap();

    assert!(refused(register(&home, "api", "API", &odd, json!({}))));
    assert!(!home.project_folder("api").exists());
}

// Only Linux allows a name that is not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn does_not_resolve_a_directory_by_its_lossy_name() {
    let (folder, home, _directory) = web();
    let registered = directory(folder.path(), "api\u{fffd}");
    register(&home, "api", "API", &registered, json!({})).unwrap();
    let odd = registered.with_file_name(OsStr::from_bytes(b"api\xff"));
    fs::create_dir(&odd).unwrap();

    let resolved = home.resolve(&odd);

    assert!(
        matches!(resolved, Err(Error::ProjectNotRegistered { .. })),
        "{resolved:?}"
    );
}

#[test]
fn keeps_the_fields_of_a_link_that_a_newer_version_wrote() {
    let (_folder, home, _directory) = web();
    let task = home.find_task("WEB-1", None).unwrap();
    let path = task.folder.join("task.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    stored["continues"] = json!({"code": "WEB-9", "kind": "fix", "detectedBy": null,
        "reason": null, "later": 1});
    fs::write(&path, stored.to_string()).unwrap();

    let data = TaskData::read(&task.folder, &task.code).unwrap();
    data.save(&task.folder).unwrap();

    let written: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(written, stored);
}

#[test]
fn keeps_the_argani_home_out_of_a_working_paths_match() {
    let (folder, home, _directory) = web();
    let parent = folder.path().canonicalize().unwrap();
    let root = home.root().canonicalize().unwrap();
    let inside = root.join("projects");
    let elsewhere = directory(&parent, "elsewhere");
    // Patterns that match the directory holding the home, the home, and a folder inside it.
    let patterns = [parent.clone(), root.clone(), inside.clone()];
    let update = changes(json!({"workingPaths": patterns}));
    home.update_project(&locks(&home), &holder(), "web", update)
        .unwrap();

    for directory in [&parent, &root, &inside, &elsewhere] {
        let resolved = home.resolve(directory);

        assert!(
            matches!(resolved, Err(Error::ProjectNotRegistered { .. })),
            "{directory:?}: {resolved:?}"
        );
    }
}

#[test]
fn creates_no_task_for_a_project_with_violations() {
    let (_folder, home, directory) = web();
    let path = home.project_file("web");
    let edited = fs::read_to_string(&path)
        .unwrap()
        .replace("\"name\"", "\"acLimit\":0,\"name\"");
    fs::write(path, edited).unwrap();

    let refused = create(&home, &directory, &directory, "b");

    assert!(
        matches!(refused, Err(Error::ConfigInvalid { .. })),
        "{refused:?}"
    );
}

#[test]
fn accepts_no_origin_whose_number_two_folders_have() {
    let (_folder, home, _directory) = web();
    fs::create_dir(home.tasks_folder("web").join("001-b")).unwrap();
    let project = home.project("web").unwrap();
    let origin = TaskCode::parse("WEB-1").unwrap();

    let checked = home.check_origin(&project, &origin, None, &|_| true);

    assert!(matches!(checked, Err(Error::RegistryInconsistent { .. })));
}

#[test]
fn names_no_task_file_through_a_link_or_with_a_control_character() {
    let (_folder, home, _directory) = web();
    let task = home.find_task("WEB-1", None).unwrap().folder;
    std::os::unix::fs::symlink("/etc", task.join("review")).unwrap();
    std::os::unix::fs::symlink("/etc/hostname", task.join("spec.md")).unwrap();

    for name in ["review/passwd", "spec.md", "a\0b", "a\nb", "a\rb"] {
        assert_eq!(home.task_file(&task, name), None, "{name:?}");
    }
}

#[test]
fn refuses_links_to_a_part_that_is_not_one_part() {
    let origin = TaskCode::parse("WEB-1").unwrap();
    let part = |index, after| SplitPart {
        index,
        description: "d".to_owned(),
        reason: SplitReason::AcLimit,
        after,
    };

    let unknown = [part(2, vec![SplitAfter::Part(9)])];
    let twice = [part(2, vec![]), part(2, vec![])];

    assert!(split_order(&origin, &unknown).is_err());
    assert!(split_order(&origin, &twice).is_err());
}

#[test]
fn names_the_whole_key_of_a_handover_violation() {
    let (folder, home, _directory) = web();
    let other = directory(folder.path(), "api");
    let handover = json!({"handover": [{"step": "merge", "by": "argani", "command": " "}]});

    let refused = register(&home, "api", "API", &other, handover);

    let Err(Error::ConfigInvalid { violations, .. }) = refused else {
        panic!("{refused:?}");
    };
    assert_eq!(violations[0].key, "handover.0.command");
}

// req: FR-BRD-007 AC 5
#[test]
fn makes_each_file_durable_before_the_next_one() {
    use argani_platform::Operation::*;
    use argani_platform::test_interface::{Step, record};
    let (folder, home, directory) = web();
    let other = super::testing::directory(folder.path(), "api");
    let names = |steps: Vec<Step>, wanted: &[&str]| -> Vec<(argani_platform::Operation, String)> {
        steps
            .into_iter()
            .filter(|step| step.operation != CreateDirectory)
            // The lock holder is written too.
            .filter(|step| step.path.extension().is_none_or(|e| e != "lock"))
            .map(|step| {
                let name = step.path.file_name().unwrap().to_string_lossy();
                let name = match name.as_ref() {
                    temporary if temporary.starts_with(".tmp-") => "tmp",
                    staging if staging.starts_with(".new-") => "staging",
                    other => other,
                };
                (step.operation, name.to_owned())
            })
            .filter(|(_, name)| wanted.is_empty() || wanted.contains(&name.as_str()))
            .collect()
    };
    let replaced = |file: &str, folder: &str| {
        [
            (CreateTemporary, "tmp"),
            (Write, "tmp"),
            (SyncFile, "tmp"),
            (Rename, file),
            (SyncDirectory, folder),
        ]
        .map(|(operation, name)| (operation, name.to_owned()))
    };
    let appended = |file: &str| [(Append, file), (SyncFile, file)].map(|(o, n)| (o, n.to_owned()));

    let held = locks(&home);
    let tasks = home.lock_tasks(&held, &holder(), "web").unwrap();
    let new = NewTask {
        request: "b",
        working_directory: &directory,
        project_root: &directory,
        link: NewLink::None,
    };
    let (prepared, steps) = record(|| tasks.prepare(&new));
    // Making the folder visible writes nothing more into it.
    let (published, renamed) = record(|| prepared.unwrap().publish().map(|(task, _)| task));
    let published = published.unwrap();
    assert_eq!(
        names(renamed, &[]),
        [
            (Rename, "02-b".to_owned()),
            (SyncDirectory, "tasks".to_owned()),
            (Append, "ledger.jsonl".to_owned()),
            (SyncFile, "ledger.jsonl".to_owned())
        ]
    );
    assert!(published.folder.join("history.jsonl").is_file());
    drop(tasks);
    let expected = [
        &appended("ledger.jsonl")[..],
        &replaced("request.md", "staging"),
        &appended("history.jsonl"),
        &replaced("task.json", "staging"),
    ]
    .concat();
    assert_eq!(names(steps, &[]), expected);

    let (registered, steps) = record(|| register(&home, "api", "API", &other, json!({})));
    registered.unwrap();
    assert_eq!(names(steps, &[]), replaced("project.json", "api"));
}

#[test]
fn reads_no_project_file_above_a_million_bytes() {
    let content = " ".repeat(1_000_001);

    let parsed = parse_project(content.as_bytes(), "web", Path::new("/h"), false);

    let Err(Unreadable::Invalid(violations)) = parsed else {
        panic!("{parsed:?}");
    };
    assert_eq!(
        violations[0].problem,
        key::PROJECT_CONFIG_INVALID_PROBLEM_ABOVE_LIMIT
    );
}

#[test]
fn reports_a_data_folder_that_cannot_be_created() {
    let (_folder, home, _directory) = web();
    let events = home.root().join("events");
    fs::remove_dir(&events).unwrap();
    fs::write(events, "").unwrap();

    assert!(refused(home.ensure()));
}

#[test]
fn numbers_no_part_of_a_report_that_is_not_one() {
    let (_folder, home, _directory) = web();
    let origin = TaskCode::parse("WEB-1").unwrap();
    let part = SplitPart {
        index: 2,
        description: "d".to_owned(),
        reason: SplitReason::AcLimit,
        after: vec![SplitAfter::Part(3)],
    };

    let numbered = home.number_parts("web", &origin, &[part]);

    assert!(matches!(
        numbered,
        Err(Error::SplitReportInvalid { index: 3, .. })
    ));
}

#[test]
fn resolves_the_symlinks_of_registered_paths_and_patterns() {
    let (folder, home) = home();
    let base = folder.path().canonicalize().unwrap();
    let real = directory(&base, "real");
    let web = directory(&base, "web");
    std::os::unix::fs::symlink(&real, base.join("wt")).unwrap();
    let patterns = json!({"workingPaths": [base.join("wt/web-*")]});
    register(&home, "web", "WEB", &web, patterns).unwrap();
    fs::create_dir(real.join("web-1")).unwrap();

    let resolved = home.resolve(&base.join("wt/web-1")).unwrap();

    assert_eq!(resolved.root, real.join("web-1"));
}

#[test]
fn keeps_a_directory_that_became_a_symlink_with_its_project() {
    let (folder, home) = home();
    let base = folder.path().canonicalize().unwrap();
    let web = directory(&base, "old/web");
    register(&home, "web", "WEB", &web, json!({})).unwrap();
    let parent = web.parent().unwrap();
    let moved = parent.with_file_name("moved");
    fs::rename(parent, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, parent).unwrap();

    assert_eq!(home.resolve(&web).unwrap().project, "web");
    let again = register(&home, "api", "API", &web, json!({}));
    assert!(
        matches!(again, Err(Error::RegistryInconsistent { .. })),
        "{again:?}"
    );
}

#[test]
fn refuses_a_directory_that_holds_the_argani_home_under_another_unicode_form() {
    let folder = tempfile::tempdir().unwrap();
    let holder_of_home = folder.path().canonicalize().unwrap().join("cafe\u{301}");
    fs::create_dir(&holder_of_home).unwrap();
    let root = holder_of_home.join(".argani");
    let home = ArganiHome::locate(Some(root.as_os_str()), None).unwrap();
    home.ensure().unwrap();

    let refused = register(&home, "web", "WEB", &holder_of_home, json!({}));

    assert!(
        matches!(refused, Err(Error::ConfigInvalid { .. })),
        "{refused:?}"
    );
    let inside = home.resolve(&home.root().join("projects"));
    assert!(matches!(inside, Err(Error::ProjectNotRegistered { .. })));
}

fn code_of(text: &str) -> TaskCode {
    TaskCode::parse(text).unwrap()
}
