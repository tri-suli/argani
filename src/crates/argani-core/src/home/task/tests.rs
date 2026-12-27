use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

use argani_messages::key;
use argani_platform::lock::{ActionLocks, Lock, LockGuard};
use argani_platform::test_interface::record;
use serde_json::{Value, json};

use super::*;
use crate::home::testing::{
    directory, holder, home, locks, patient_locks, register, run_together, tree, wait_for_start,
};
use crate::home::{
    CheckedOrigin, DetectedBy, Error, Link, LinkKind, RegistryProblem, SplitReason, TaskData,
};

/// A home with project `web` (`WEB`) and its registered directory.
fn web() -> (tempfile::TempDir, ArganiHome, PathBuf) {
    let (folder, home) = home();
    let directory = directory(folder.path(), "web");
    register(&home, "web", "WEB", &directory, json!({})).unwrap();
    (folder, home, directory)
}

fn request<'a>(text: &'a str, directory: &'a Path, link: NewLink<'a>) -> NewTask<'a> {
    NewTask {
        request: text,
        working_directory: directory,
        project_root: directory,
        link,
    }
}

fn create(home: &ArganiHome, directory: &Path, text: &str) -> Result<FoundTask> {
    let locks = patient_locks(home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    tasks
        .prepare(&request(text, directory, NewLink::None))?
        .publish()
        .map(|(task, _)| task)
}

fn code(text: &str) -> TaskCode {
    TaskCode::parse(text).unwrap()
}

/// An origin as `check_origin` returns it.
fn checked(text: &str) -> CheckedOrigin {
    let (_folder, home, _directory) = web();
    fs::create_dir_all(folder_of(&home, &format!("{:02}-x", code(text).number))).unwrap();
    let project = home.project("web").unwrap();
    home.check_origin(&project, &code(text), None, &|_| true)
        .unwrap()
}

fn task_lock(locks: &ActionLocks, number: u64) -> LockGuard<'_> {
    let lock = Lock::Task {
        project: "web".to_owned(),
        number,
    };
    locks.acquire(&lock, &holder()).unwrap()
}

fn folder_of(home: &ArganiHome, name: &str) -> PathBuf {
    home.project_folder("web").join("tasks").join(name)
}

fn folders(home: &ArganiHome) -> Vec<String> {
    let found = home.task_folders("web").unwrap();
    found.into_iter().map(|folder| folder.name).collect()
}

fn ledger(home: &ArganiHome) -> Vec<Value> {
    let text = fs::read_to_string(home.ledger_file()).unwrap();
    text.lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect()
}

// req: FR-BRD-007 AC 1, FR-BRD-009 AC 1
#[test]
fn creates_the_next_task_with_its_files() -> Result<()> {
    let (_folder, home, directory) = web();
    for number in 1..12 {
        fs::create_dir_all(folder_of(&home, &format!("{number:02}-done-{number}"))).unwrap();
    }

    // The task is created below the registered directory.
    let working = directory.join("sub");
    fs::create_dir(&working).unwrap();
    let root = home.resolve(&working)?.root;
    let text = "Tambah  halaman\nkontak";
    let locks = patient_locks(&home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    let new = NewTask {
        project_root: &root,
        ..request(text, &working, NewLink::None)
    };
    let (task, _) = tasks.prepare(&new)?.publish()?;
    drop(tasks);

    assert_eq!(task.code.to_string(), "WEB-12");
    assert_eq!(task.slug, "tambah-halaman-kontak");
    assert_eq!(task.title, "Tambah halaman kontak");
    assert_eq!(task.folder, folder_of(&home, "12-tambah-halaman-kontak"));
    assert_eq!(
        fs::read_to_string(task.folder.join("request.md"))
            .ok()
            .as_deref(),
        Some("Tambah  halaman\nkontak")
    );
    let data: Value =
        serde_json::from_slice(&fs::read(task.folder.join("task.json")).unwrap()).unwrap();
    assert_eq!(
        data["workingDirectory"],
        json!(working.display().to_string())
    );
    assert_eq!(data["projectRoot"], json!(directory.display().to_string()));
    assert_eq!(data.get("continues"), Some(&Value::Null));
    assert_eq!(data["after"], json!([]));
    let entry = &ledger(&home)[0];
    assert_eq!(
        (
            &entry["kind"],
            &entry["prefix"],
            &entry["project"],
            &entry["number"]
        ),
        (
            &json!("task-number"),
            &json!("WEB"),
            &json!("web"),
            &json!(12)
        )
    );
    Ok(())
}

#[test]
fn shows_the_folder_only_after_its_history_has_the_first_stage() -> Result<()> {
    let (_folder, home, directory) = web();
    let locks = locks(&home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    let prepared = tasks.prepare(&request("Judul", &directory, NewLink::None))?;
    assert!(folders(&home).is_empty());
    assert_eq!(
        (prepared.code.to_string().as_str(), prepared.skipped_lines),
        ("WEB-1", 0)
    );

    let (published, steps) = record(|| prepared.publish().map(|(task, _)| task));
    let task = published?;

    assert_eq!(steps[0].path, task.folder);
    let history = fs::read_to_string(task.folder.join("history.jsonl")).unwrap();
    let entry: Value = serde_json::from_str(history.trim_end()).unwrap();
    assert_eq!(history.lines().count(), 1);
    assert!(
        entry["ts"].as_str().is_some_and(|ts| ts.ends_with('Z')),
        "{entry}"
    );
    assert_eq!(
        (
            &entry["kind"],
            &entry["stage"],
            &entry["column"],
            &entry["reason"]
        ),
        (
            &json!("stage"),
            &json!("needs-intake"),
            &json!("Intake"),
            &Value::Null
        )
    );
    Ok(())
}

// req: FR-BRD-007 AC 2, FR-BRD-007 AC 6
#[test]
fn never_gives_a_number_again() -> Result<()> {
    let (_folder, home, directory) = web();
    for text in ["a", "b"] {
        create(&home, &directory, text)?;
    }
    fs::write(folder_of(&home, "02-b").join("cancel.md"), "# Cancelled").unwrap();
    fs::remove_dir_all(folder_of(&home, "02-b")).unwrap();
    assert_eq!(create(&home, &directory, "c")?.code.number, 3);

    fs::remove_dir_all(home.project_folder("web")).unwrap();
    register(&home, "web", "WEB", &directory, json!({}))?;

    assert_eq!(create(&home, &directory, "d")?.code.number, 4);
    Ok(())
}

#[test]
fn marks_a_folder_removed_by_hand_when_the_next_task_is_created() -> Result<()> {
    let (_folder, home, directory) = web();
    let first = create(&home, &directory, "a")?;
    fs::remove_dir_all(first.folder).unwrap();

    create(&home, &directory, "b")?;

    let kinds: Vec<_> = ledger(&home)
        .iter()
        .map(|entry| entry["kind"].clone())
        .collect();
    assert_eq!(
        kinds,
        [
            "task-number",
            "task-summary",
            "task-missing",
            "task-number",
            "task-summary"
        ]
    );
    Ok(())
}

#[test]
fn skips_damaged_ledger_lines_and_counts_them() -> Result<()> {
    let (_folder, home, directory) = web();
    let lines = concat!(
        "{\"cut\n\n[1]\n{\"kind\":\"task-summary\"}\n",
        "{\"kind\":\"task-number\",\"prefix\":\"WEB\"}\n",
        "{\"kind\":\"task-number\",\"prefix\":\"web\",\"project\":\"old\",\"number\":7}\n",
        "{\"kind\":\"task-number\",\"prefix\":\"API\",\"project\":\"api\",\"number\":90}\n",
    );
    fs::write(home.ledger_file(), lines).unwrap();
    let locks = locks(&home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;

    let prepared = tasks.prepare(&request("a", &directory, NewLink::None))?;

    assert_eq!((prepared.code.number, prepared.skipped_lines), (8, 5));
    Ok(())
}

#[test]
fn refuses_a_slug_that_a_task_already_has() -> Result<()> {
    let (_folder, home, directory) = web();
    create(&home, &directory, "Tambah halaman")?;

    let error = create(&home, &directory, "tambah: HALAMAN").err();

    assert!(
        matches!(&error, Some(Error::TaskExists { task, slug }) if task.number == 1 && slug == "tambah-halaman"),
        "{error:?}"
    );
    assert_eq!(error.and_then(|e| e.key()), Some(key::TASK_EXISTS));
    assert_eq!(folders(&home), ["01-tambah-halaman"]);
    Ok(())
}

// req: FR-BRD-007 AC 3
#[test]
fn gives_eight_processes_eight_numbers_without_a_gap() {
    const HOME: &str = "ARGANI_CORE_TEST_HOME";
    const EACH: usize = 5;
    if let Some(root) = std::env::var_os(HOME) {
        // One of the eight processes.
        let home = ArganiHome::locate(Some(&root), None).unwrap();
        let directory = home.project("web").unwrap().paths[0].clone();
        let process = std::process::id();
        wait_for_start(&home);
        for task in 0..EACH {
            create(&home, &directory, &format!("task {process} {task}")).unwrap();
        }
        return;
    }
    let (_folder, home, _directory) = web();
    run_together("gives_eight_processes_eight_numbers", HOME, &home, 8);

    let mut numbers: Vec<_> = home
        .task_folders("web")
        .unwrap()
        .iter()
        .filter_map(|f| f.number)
        .collect();
    numbers.sort_unstable();
    assert_eq!(numbers, (1..=8 * EACH as u64).collect::<Vec<_>>());
}

/// The power fails after every file operation of a registration, a creation, and an export: what is
/// visible then is whole, and the next task gets a number of its own.
// req: FR-QAS-008 AC 3
#[test]
fn has_no_empty_task_json_when_the_power_fails() {
    use argani_platform::test_interface::lose_power_after;

    for operation in 1.. {
        let (folder, home) = home();
        let directory = directory(folder.path(), "web");
        let ended = lose_power_after(folder.path(), operation, || {
            register(&home, "web", "WEB", &directory, json!({})).unwrap();
            create(&home, &directory, "first").unwrap();
            crate::board::export(&home, &json!({"projects": []})).unwrap();
        });

        let whole = |file: &Path| match fs::read(file) {
            Ok(content) => {
                let value = serde_json::from_slice::<Value>(&content);
                assert!(value.is_ok(), "{operation}: {} {value:?}", file.display());
            }
            Err(error) => assert_eq!(error.kind(), std::io::ErrorKind::NotFound),
        };
        let project = home.project_folder("web").join("project.json");
        whole(&project);
        whole(&home.board_file());
        whole(&home.root().join("home.json"));
        let ledger = crate::ledger::read(&home).unwrap().entries;
        for task in home.task_folders("web").unwrap_or_default() {
            assert_eq!(
                fs::read_to_string(task.path.join("request.md")).unwrap(),
                "first"
            );
            assert!(task.path.join("task.json").is_file(), "{operation}");
            whole(&task.path.join("task.json"));
            let numbered = |entry: &_| matches!(entry, crate::ledger::Entry::TaskNumber { .. });
            assert!(ledger.iter().any(numbered), "{operation}");
        }
        if project.is_file() {
            create(&home, &directory, "next").unwrap();
            let folders = home.task_folders("web").unwrap();
            let mut numbers: Vec<_> = folders.iter().map(|folder| folder.number).collect();
            numbers.dedup();
            assert_eq!(numbers.len(), folders.len(), "{operation}");
        }
        if ended.is_some() {
            assert!(operation > 20, "{operation}");
            break;
        }
    }
}

// req: FR-BRD-007 AC 4, FR-BRD-027 AC 5
#[test]
fn survives_a_stop_after_every_file_operation_of_a_creation() {
    const HOME: &str = "ARGANI_CORE_TEST_STOPPED_HOME";
    if let Some(root) = std::env::var_os(HOME) {
        let home = ArganiHome::locate(Some(&root), None).unwrap();
        let directory = home.project("web").unwrap().paths[0].clone();
        create(&home, &directory, "stopped").unwrap();
        return;
    }
    let mut stops = 0;
    for operation in 1.. {
        let (_folder, home, directory) = web();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "survives_a_stop_after_every_file_operation",
                "--test-threads=1",
            ])
            .env(HOME, home.root())
            .env(
                "ARGANI_TEST_CRASH_AFTER_FILE_OPERATION",
                operation.to_string(),
            )
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        if status.success() {
            break;
        }
        stops += 1;

        let next = create(&home, &directory, "next").unwrap();

        let found = home.task_folders("web").unwrap();
        let mut numbers: Vec<_> = found.iter().filter_map(|folder| folder.number).collect();
        numbers.dedup();
        assert_eq!(numbers.len(), found.len(), "operation {operation}");
        assert!(numbers.contains(&next.code.number));
        let recorded = crate::ledger::read(&home).unwrap().entries;
        assert!(
            !recorded
                .iter()
                .any(|entry| matches!(entry, crate::ledger::Entry::TaskMissing { .. })),
            "operation {operation}"
        );
        for folder in found {
            assert!(
                folder.path.join("request.md").is_file(),
                "operation {operation}"
            );
        }
    }
    assert!(stops >= 10, "{stops}");
}

#[test]
fn removes_the_unfinished_folders_older_than_an_hour() -> Result<()> {
    let (_folder, home, directory) = web();
    let old = folder_of(&home, ".new-1-old");
    let fresh = folder_of(&home, ".new-1-new");
    fs::create_dir_all(&old).unwrap();
    fs::create_dir_all(&fresh).unwrap();
    let stamp = SystemTime::now() - Duration::from_secs(3660);
    fs::File::open(&old).unwrap().set_modified(stamp).unwrap();
    assert!(folders(&home).is_empty());

    create(&home, &directory, "a")?;

    assert!(!old.exists() && fresh.exists());
    Ok(())
}

#[test]
fn links_a_fix_to_a_done_task_of_the_same_project() -> Result<()> {
    let (_folder, home, directory) = web();
    let origin = create(&home, &directory, "origin")?;
    let before = tree(&origin.folder);
    let locks = locks(&home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    let done = |_: &Path| true;
    let open = |_: &Path| false;

    let wanted = code("web-1");
    let link = NewLink::Fixes {
        origin: &wanted,
        is_done: &done,
    };
    let task = tasks
        .prepare(&request("fix it", &directory, link))?
        .publish()?
        .0;

    let data = TaskData::read(&task.folder, &task.code)?;
    assert_eq!(
        data.continues,
        Some(Link {
            unknown: serde_json::Map::new(),
            code: "WEB-1".to_owned(),
            kind: LinkKind::Fix,
            detected_by: Some(DetectedBy::Human),
            reason: None
        })
    );
    assert!(!data.continues_edited);
    assert_eq!(tree(&origin.folder), before);
    let summary = ledger(&home).pop().unwrap();
    assert_eq!(
        (&summary["code"], &summary["continues"]),
        (&json!("WEB-2"), &json!({"code": "WEB-1", "kind": "fix"}))
    );

    for (wanted, stage_done) in [("WEB-1", false), ("WEB-9", true), ("API-1", true)] {
        let is_done: &dyn Fn(&Path) -> bool = if stage_done { &done } else { &open };
        let wanted = code(wanted);
        let link = NewLink::Fixes {
            origin: &wanted,
            is_done,
        };
        let error = tasks.prepare(&request("again", &directory, link)).err();
        assert!(
            matches!(&error, Some(Error::FixesOriginInvalid { .. })),
            "{error:?}"
        );
        assert_eq!(error.and_then(|e| e.key()), Some(key::FIXES_ORIGIN_INVALID));
    }
    assert_eq!(folders(&home).len(), 2);
    Ok(())
}

#[test]
fn refuses_a_link_to_itself_or_back() -> Result<()> {
    let (_folder, home, directory) = web();
    let first = create(&home, &directory, "first")?;
    let second = create(&home, &directory, "second")?;
    let project = home.project("web")?;
    let done = |_: &Path| true;
    home.check_origin(&project, &first.code, Some(&second.code), &done)?;
    assert!(
        home.check_origin(&project, &first.code, Some(&first.code), &done)
            .is_err()
    );

    let mut data = TaskData::read(&second.folder, &second.code)?;
    let checked = home.check_origin(&project, &first.code, Some(&second.code), &done)?;
    data.add_link(&checked, LinkKind::FollowUp)?;
    let locks = locks(&home);
    data.write(&second.folder, &task_lock(&locks, 2))?;

    assert!(
        home.check_origin(&project, &second.code, Some(&first.code), &done)
            .is_err()
    );
    Ok(())
}

#[test]
fn corrects_a_link_and_remembers_that_a_person_did() -> Result<()> {
    let (_folder, home, directory) = web();
    let task = create(&home, &directory, "a")?;
    let mut data = TaskData::read(&task.folder, &task.code)?;
    let origin = checked("WEB-12");

    assert!(matches!(
        data.change_link(LinkKind::Fix),
        Err(Error::TaskLinkNotFound)
    ));
    let rejected = data
        .record_detected_link(&origin, LinkKind::Fix, " \n")
        .err();
    assert_eq!(
        rejected.and_then(|e| e.key()),
        Some(key::TASK_LINK_REJECTED)
    );
    assert!(data.record_detected_link(&origin, LinkKind::FollowUp, "same form")?);
    assert!(!data.record_detected_link(&origin, LinkKind::Fix, "again")?);
    let exists = data.add_link(&origin, LinkKind::Fix).err();
    assert!(matches!(&exists, Some(Error::TaskLinkExists { origin }) if origin == "WEB-12"));
    assert_eq!(exists.and_then(|e| e.key()), Some(key::TASK_LINK_EXISTS));
    assert!(!data.change_link(LinkKind::FollowUp)? && !data.continues_edited);
    assert!(data.change_link(LinkKind::Fix)? && data.continues_edited);
    let other = data.remove_link(&code("WEB-11")).err();
    assert_eq!(other.and_then(|e| e.key()), Some(key::TASK_LINK_NOT_FOUND));
    data.remove_link(&code("web-12"))?;
    assert_eq!(data.continues, None);
    assert!(data.continues_edited);
    assert!(!data.record_detected_link(&origin, LinkKind::Fix, "again")?);
    Ok(())
}

// req: FR-ART-002 AC 2
#[test]
fn pads_the_number_of_the_folder_to_two_digits() -> Result<()> {
    let (_folder, home, directory) = web();
    for name in ["satu", "dua"] {
        create(&home, &directory, name)?;
    }

    let task = create(&home, &directory, "Tambah halaman kontak")?;

    assert_eq!(task.code.to_string(), "WEB-3");
    assert_eq!(task.folder, folder_of(&home, "03-tambah-halaman-kontak"));
    assert!(task.folder.is_dir());
    Ok(())
}

#[test]
fn removes_a_link_to_an_origin_whose_folder_was_deleted() -> Result<()> {
    let (_folder, home, directory) = web();
    let origin = create(&home, &directory, "origin")?;
    let task = create(&home, &directory, "next")?;
    let project = home.project("web")?;
    let checked = home.check_origin(&project, &origin.code, Some(&task.code), &|_| true)?;
    let locks = locks(&home);
    let lock = task_lock(&locks, task.code.number);
    let mut data = TaskData::read(&task.folder, &task.code)?;
    data.add_link(&checked, LinkKind::Fix)?;
    data.write(&task.folder, &lock)?;
    fs::remove_dir_all(&origin.folder).unwrap();

    let other = data.remove_link(&code("WEB-11")).err();
    assert_eq!(other.and_then(|e| e.key()), Some(key::TASK_LINK_NOT_FOUND));
    data.remove_link(&origin.code)?;
    data.write(&task.folder, &lock)?;

    assert_eq!(TaskData::read(&task.folder, &task.code)?.continues, None);
    Ok(())
}

#[test]
fn keeps_the_first_language_and_the_fields_of_a_newer_version() -> Result<()> {
    let (_folder, home, directory) = web();
    let task = create(&home, &directory, "a")?;
    let path = task.folder.join("task.json");
    let mut stored: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(stored.get("requestLanguage").is_none());
    stored["later"] = json!({"a": 1});
    fs::write(&path, stored.to_string()).unwrap();

    let mut data = TaskData::read(&task.folder, &task.code)?;
    assert!(data.set_request_language("id"));
    assert!(!data.set_request_language("en"));
    data.split_reason = Some(SplitReason::AcLimit);
    let locks = locks(&home);
    data.write(&task.folder, &task_lock(&locks, 1))?;

    stored["requestLanguage"] = json!("id");
    stored["splitReason"] = json!("ac-limit");
    let written: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert_eq!(written, stored);
    Ok(())
}

#[test]
fn reports_task_data_that_cannot_be_used() -> Result<()> {
    let (_folder, home, directory) = web();
    let task = create(&home, &directory, "a")?;
    let path = task.folder.join("task.json");
    let data = TaskData::read(&task.folder, &task.code)?;

    for content in ["{", "{\"schemaVersion\":1}"] {
        fs::write(&path, content).unwrap();
        let error = TaskData::read(&task.folder, &task.code).err();
        assert!(
            matches!(&error, Some(Error::TaskDataInvalid { .. })),
            "{content}"
        );
        assert_eq!(error.and_then(|e| e.key()), Some(key::TASK_DATA_INVALID));
    }
    fs::write(&path, "{\"schemaVersion\":2}").unwrap();
    assert!(matches!(
        TaskData::read(&task.folder, &task.code),
        Err(Error::HomeSchemaNewer { found: 2, .. })
    ));
    fs::remove_file(&path).unwrap();
    assert!(TaskData::read(&task.folder, &task.code).is_err());
    let locks = locks(&home);
    assert!(matches!(
        data.write(&task.folder.join("missing"), &task_lock(&locks, 1)),
        Err(Error::Io { .. })
    ));
    Ok(())
}

// req: FR-BRD-008 AC 1
#[test]
fn finds_a_task_by_its_code_from_anywhere_and_by_its_slug_in_the_project() -> Result<()> {
    let (_folder, home, directory) = web();
    create(&home, &directory, "satu")?;
    create(&home, &directory, "dua")?;
    let third = create(&home, &directory, "perbaiki menu")?;
    assert_eq!(third.folder, folder_of(&home, "03-perbaiki-menu"));

    assert_eq!(home.find_task("web-3", None)?, third);
    assert_eq!(home.find_task("perbaiki-menu", Some("web"))?, third);
    for (word, project) in [
        ("perbaiki-menu", None),
        ("WEB-9", Some("web")),
        ("API-1", None),
    ] {
        let error = home.find_task(word, project).err();
        assert!(
            matches!(&error, Some(Error::TaskNotFound { task }) if task == word),
            "{error:?}"
        );
        assert_eq!(error.and_then(|e| e.key()), Some(key::TASK_NOT_FOUND));
    }
    Ok(())
}

#[test]
fn prefers_the_code_over_a_slug_of_the_same_form() -> Result<()> {
    let (_folder, home, directory) = web();
    let first = create(&home, &directory, "a")?;
    let named = create(&home, &directory, "web 1")?;
    let other = create(&home, &directory, "http 2")?;

    assert_eq!(home.find_task("web-1", Some("web"))?, first);
    assert_eq!(home.find_task("http-2", Some("web"))?, other);
    assert_eq!(named.slug, "web-1");
    Ok(())
}

// req: FR-BRD-008 AC 2
#[test]
fn refuses_two_folders_with_the_same_number() {
    let (_folder, home, _directory) = web();
    fs::create_dir_all(folder_of(&home, "03-a")).unwrap();
    fs::create_dir_all(folder_of(&home, "003-b")).unwrap();

    let error = home.find_task("WEB-3", None).err();

    assert!(
        matches!(&error, Some(Error::RegistryInconsistent { problem: RegistryProblem::TaskFoldersClash(names), .. }) if names == &["003-b", "03-a"]),
        "{error:?}"
    );
}

#[test]
fn lists_folders_with_a_wrong_name_without_a_number() {
    let (_folder, home, _directory) = web();
    let wrong = [
        "3-a",
        "00-a",
        "01--a",
        "01-A",
        "01",
        "xx-a",
        "99999999999999999999-a",
        "01-",
    ];
    for name in wrong.iter().chain(&["100-ok"]) {
        fs::create_dir_all(folder_of(&home, name)).unwrap();
    }

    let found = home.task_folders("web").unwrap();

    let numbered: Vec<_> = found.iter().filter_map(|f| f.number).collect();
    assert_eq!((found.len(), numbered), (wrong.len() + 1, vec![100]));
}

#[test]
fn refuses_tasks_while_two_projects_share_a_prefix() -> Result<()> {
    let (folder, home, directory_) = web();
    create(&home, &directory_, "a")?;
    let other = directory(folder.path(), "other");
    register(&home, "other", "OTH", &other, json!({}))?;
    let path = home.project_file("other");
    let edited = fs::read_to_string(&path).unwrap().replace("OTH", "WEB");
    fs::write(&path, edited).unwrap();
    let locks = locks(&home);

    let errors = [
        home.find_task("WEB-1", None).err(),
        home.lock_tasks(&locks, &holder(), "web").err(),
    ];

    for error in errors {
        assert!(
            matches!(&error, Some(Error::RegistryInconsistent { problem: RegistryProblem::ProjectsSharePrefix(names), .. }) if names == &["other", "web"]),
            "{error:?}"
        );
    }
    Ok(())
}

// req: FR-BRD-004 AC 2
#[test]
fn keeps_the_prefix_after_the_folder_of_the_only_task_is_deleted() -> Result<()> {
    let (_folder, home, directory) = web();
    let task = create(&home, &directory, "a")?;
    fs::write(task.folder.join("cancel.md"), "# Cancelled").unwrap();
    fs::remove_dir_all(&task.folder).unwrap();

    let changes = json!({"prefix": "WBS"}).as_object().cloned().unwrap();
    let refused = home.update_project(&locks(&home), &holder(), "web", changes);

    assert!(matches!(refused, Err(Error::ConfigInvalid { .. })));
    assert_eq!(home.project("web")?.prefix, "WEB");
    Ok(())
}

// FR-BRD-004 AC 3 holds only when the task comes first, so it has no marker here.
#[test]
fn never_lets_a_new_prefix_race_the_first_task() {
    for _ in 0..20 {
        let (_folder, home, directory) = web();
        let changes = json!({"prefix": "WBS"}).as_object().cloned().unwrap();

        let (renamed, task) = std::thread::scope(|scope| {
            let rename = scope
                .spawn(|| home.update_project(&locks(&home), &holder(), "web", changes.clone()));
            let task = create(&home, &directory, "a");
            (rename.join().unwrap(), task)
        });

        // The creation always succeeds; the change is refused when the task came first.
        let stored = home.project("web").unwrap().prefix;
        assert_eq!(task.unwrap().code.prefix, stored);
        assert_eq!(renamed.is_ok(), stored == "WBS");
    }
}

// The order in which FR-BRD-004 AC 3 refuses nothing: no task exists yet, so both succeed.
#[test]
fn gives_the_first_task_the_prefix_that_was_changed_before_it() -> Result<()> {
    let (_folder, home, directory) = web();
    let changes = json!({"prefix": "WBS"}).as_object().cloned().unwrap();

    home.update_project(&locks(&home), &holder(), "web", changes)?;
    let task = create(&home, &directory, "a")?;

    assert_eq!(home.project("web")?.prefix, "WBS");
    assert_eq!(task.code.prefix, "WBS");
    Ok(())
}

#[test]
fn reports_what_stops_a_creation() -> Result<()> {
    let (folder, home, directory) = web();
    assert!(matches!(
        create(&home, &folder.path().join("gone"), "a"),
        Err(Error::Io { .. })
    ));
    let tasks = home.project_folder("web").join("tasks");
    fs::create_dir_all(&tasks).unwrap();
    fs::set_permissions(&tasks, fs::Permissions::from_mode(0o500)).unwrap();
    assert!(matches!(
        create(&home, &directory, "a"),
        Err(Error::Io { .. })
    ));
    fs::set_permissions(&tasks, fs::Permissions::from_mode(0o700)).unwrap();

    fs::remove_file(home.ledger_file()).unwrap();
    fs::create_dir(home.ledger_file()).unwrap();
    let error = create(&home, &directory, "a").err();
    assert!(
        matches!(
            &error,
            Some(Error::Io { .. } | Error::LedgerUnwritable { .. })
        ),
        "{error:?}"
    );
    fs::remove_dir(home.ledger_file()).unwrap();
    fs::write(home.ledger_file(), "").unwrap();
    fs::set_permissions(home.ledger_file(), fs::Permissions::from_mode(0o400)).unwrap();
    let error = create(&home, &directory, "a").err();
    assert!(
        matches!(&error, Some(Error::LedgerUnwritable { .. })),
        "{error:?}"
    );
    assert!(folders(&home).is_empty());
    assert_eq!(error.and_then(|e| e.key()), Some(key::LEDGER_UNWRITABLE));
    Ok(())
}

#[test]
fn records_the_summary_of_a_task_when_it_is_created() -> Result<()> {
    let (_folder, home, directory) = web();

    let task = create(&home, &directory, "Export data")?;

    let entries = ledger(&home);
    let kinds: Vec<_> = entries.iter().map(|entry| entry["kind"].clone()).collect();
    assert_eq!(kinds, ["task-number", "task-summary"]);
    let data = TaskData::read(&task.folder, &task.code)?;
    for (key, value) in [
        ("code", "WEB-1"),
        ("project", "web"),
        ("title", "Export data"),
        ("column", "Intake"),
        ("createdAt", data.created_at.as_str()),
    ] {
        assert_eq!(entries[1][key], value, "{key}");
    }
    assert_eq!(entries[1]["cancelled"], false);
    Ok(())
}
