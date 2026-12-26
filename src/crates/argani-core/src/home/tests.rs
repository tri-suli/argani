//! What every operation of the home reports when the file system refuses it.

use std::ffi::OsStr;
use std::fs;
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
    tasks.prepare(&new)?.publish()
}

fn split(home: &ArganiHome, directory: &Path, description: &str) -> Result<Vec<FoundTask>> {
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
    assert!(refused(home.next_split_index("web", &origin)));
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
    let directory = folder.path().to_owned();
    let settings = Map::new();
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
    let path = created[0].folder.join("task.json");
    let mut data = TaskData::read(&created[0].folder, &created[0].code).unwrap();
    data.split_index = None;
    fs::write(path, serde_json::to_vec(&data).unwrap()).unwrap();
    let origin = TaskCode::parse("WEB-1").unwrap();

    assert_eq!(home.next_split_index("web", &origin).unwrap(), 2);
    // The description is the same, so the part is still recognised.
    assert_eq!(split(&home, &directory, "b").unwrap(), []);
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
    ];

    for (error, expected) in cases {
        assert_eq!(error.key(), expected, "{error:?}");
    }
}
