use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use argani_platform::lock::{ActionLocks, Lock, LockGuard};
use rusqlite::Connection;
use serde_json::json;

use super::*;
use crate::home::testing::{
    PROCESS_INDEX, directory, holder, home, locks, patient_locks, register, run_together,
    wait_for_start,
};
use crate::home::{FoundTask, NewLink, NewTask};
use crate::ledger::{TaskSummary, record_task_summary};

fn web() -> (tempfile::TempDir, ArganiHome, PathBuf) {
    let (folder, home) = home();
    let directory = directory(folder.path(), "web");
    register(&home, "web", "WEB", &directory, json!({})).unwrap();
    (folder, home, directory)
}

fn create(home: &ArganiHome, directory: &Path, text: &str) -> (FoundTask, Option<Error>) {
    let locks = locks(home);
    let tasks = home.lock_tasks(&locks, &holder(), "web").unwrap();
    let new = NewTask {
        request: text,
        working_directory: directory,
        project_root: directory,
        link: NewLink::None,
    };
    tasks.prepare(&new).unwrap().publish().unwrap()
}

fn task_lock(locks: &ActionLocks, number: u64) -> LockGuard<'_> {
    let lock = Lock::Task {
        project: "web".to_owned(),
        number,
    };
    locks.acquire(&lock, &holder()).unwrap()
}

fn refreshed(home: &ArganiHome) -> Result<usize> {
    let locks = locks(home);
    refresh(home, &task_lock(&locks, 1))
}

fn summary(code: &str) -> TaskSummary {
    TaskSummary {
        code: code.to_owned(),
        project: "web".to_owned(),
        title: "Gone".to_owned(),
        column: "Done".to_owned(),
        created_at: "2026-12-04T09:00:00.100Z".to_owned(),
        done_at: Some("2026-12-04T10:00:00.000Z".to_owned()),
        cancelled: false,
        continues: None,
    }
}

fn summarise(home: &ArganiHome, task: &TaskSummary) {
    let locks = locks(home);
    let of_its_project = Lock::Task {
        project: task.project.clone(),
        number: 1,
    };
    let guard = locks.acquire(&of_its_project, &holder()).unwrap();
    record_task_summary(home, task, &guard).unwrap();
}

/// Every row as text, ordered, with `-` for no value.
fn rows(home: &ArganiHome) -> Vec<String> {
    let database = Connection::open(home.index_file()).unwrap();
    let mut statement = database
        .prepare(
            "SELECT concat_ws('|', code, project, ifnull(folder, '-'), title, \
             ifnull(continues_code, '-'), ifnull(continues_kind, '-'), \
             ifnull(board_column, '-'), ifnull(created_at, '-'), ifnull(done_at, '-'), \
             ifnull(cancelled, '-')) FROM task ORDER BY code, folder",
        )
        .unwrap();
    let found = statement.query_map([], |row| row.get(0)).unwrap();
    found.collect::<std::result::Result<_, _>>().unwrap()
}

#[test]
fn holds_the_folders_and_the_summaries_of_the_folders_that_are_gone() -> Result<()> {
    let (_folder, home, directory) = web();
    let (first, _) = create(&home, &directory, "First");
    let (second, _) = create(&home, &directory, "Second");
    let data = second.folder.join("task.json");
    let linked = fs::read_to_string(&data).unwrap().replace(
        "\"continues\":null",
        "\"continues\":{\"code\":\"WEB-1\",\"kind\":\"fix\",\"detectedBy\":\"human\",\"reason\":null}",
    );
    fs::write(data, linked).unwrap();
    // A summary of a task whose folder is there never wins over the folder.
    summarise(&home, &summary("WEB-1"));
    summarise(&home, &summary("WEB-7"));
    summarise(&home, &summary("not a code"));
    let mut other = summary("API-2");
    other.project = "api".to_owned();
    other.continues = Some(crate::ledger::Continuation {
        code: "API-1".to_owned(),
        kind: LinkKind::FollowUp,
    });
    summarise(&home, &other);
    fs::write(home.ledger_file(), {
        let mut ledger = fs::read(home.ledger_file()).unwrap();
        ledger.extend(b"{\"cut\n");
        ledger
    })
    .unwrap();

    // A folder without a task number is not a task.
    fs::create_dir(home.tasks_folder("web").join("notes")).unwrap();

    assert_eq!(refreshed(&home)?, 1);

    let folder = |task: &FoundTask| task.folder.file_name().unwrap().display().to_string();
    let done = "2026-12-04T09:00:00.100Z|2026-12-04T10:00:00.000Z|0";
    assert_eq!(
        rows(&home),
        [
            format!("API-2|api|-|Gone|API-1|follow-up|Done|{done}"),
            format!("WEB-1|web|{}|First|-|-|-|-|-|-", folder(&first)),
            format!("WEB-2|web|{}|Second|WEB-1|fix|-|-|-|-", folder(&second)),
            format!("WEB-7|web|-|Gone|-|-|Done|{done}"),
        ]
    );
    Ok(())
}

#[test]
fn keeps_a_task_of_a_project_whose_file_cannot_be_read_out_of_the_index() -> Result<()> {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    summarise(&home, &summary("WEB-1"));
    fs::write(home.project_file("web"), "{").unwrap();

    refreshed(&home)?;

    assert!(rows(&home).is_empty());
    Ok(())
}

// req: FR-BRD-007 AC 7
#[test]
fn goes_on_numbering_and_builds_the_index_again_after_it_was_deleted() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    fs::remove_file(home.index_file()).unwrap();

    let (task, warning) = create(&home, &directory, "b");

    assert_eq!(task.code.to_string(), "WEB-2");
    assert!(warning.is_none(), "{warning:?}");
    let found: Vec<_> = rows(&home).iter().map(|row| row[..5].to_owned()).collect();
    assert_eq!(found, ["WEB-1", "WEB-2"]);
}

#[test]
fn builds_a_damaged_or_differently_versioned_index_again() -> Result<()> {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    let wanted = rows(&home);
    let damaged = |content: &[u8]| {
        fs::write(home.index_file(), content).unwrap();
        refreshed(&home).unwrap();
        assert_eq!(rows(&home), wanted);
    };

    damaged(b"not a database, and long enough to be taken for a header of one");
    let mut torn = fs::read(home.index_file()).unwrap();
    torn[100..].fill(0xab);
    damaged(&torn);
    damaged(b"");
    // A table that cannot be replaced.
    Connection::open(home.index_file())
        .unwrap()
        .execute_batch("DROP TABLE task; CREATE VIEW task AS SELECT 1")
        .unwrap();
    refreshed(&home)?;
    assert_eq!(rows(&home), wanted);

    let database = Connection::open(home.index_file()).unwrap();
    database
        .execute_batch("PRAGMA user_version = 99; CREATE TABLE newer (value TEXT)")
        .unwrap();
    drop(database);
    refreshed(&home)?;

    assert_eq!(rows(&home), wanted);
    let database = Connection::open(home.index_file()).unwrap();
    let kept: i64 = database
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE name = 'newer'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(kept, 0);
    Ok(())
}

#[test]
fn reports_an_index_that_cannot_be_written_and_leaves_the_data_alone() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    let mode = |mode| {
        fs::set_permissions(home.index_file(), fs::Permissions::from_mode(mode)).unwrap();
    };
    mode(0o400);
    let ledger = fs::read(home.ledger_file()).unwrap();

    let (task, warning) = create(&home, &directory, "b");

    assert!(task.folder.join("request.md").is_file());
    let warning = warning.unwrap();
    assert!(
        matches!(&warning, Error::IndexUnwritable { .. }),
        "{warning:?}"
    );
    assert_eq!(warning.key(), Some(argani_messages::key::INDEX_UNWRITABLE));
    assert!(fs::read(home.ledger_file()).unwrap().starts_with(&ledger));
    mode(0o600);
    refreshed(&home).unwrap();
    assert_eq!(rows(&home).len(), 2);
}

#[test]
fn leaves_an_index_that_another_writer_keeps() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    let database = Connection::open(home.index_file()).unwrap();
    database.execute_batch("BEGIN EXCLUSIVE").unwrap();

    let outcome = refreshed(&home);

    assert!(matches!(outcome, Err(Error::IndexUnwritable { .. })));
    database.execute_batch("ROLLBACK").unwrap();
    assert_eq!(rows(&home).len(), 1);
}

#[test]
fn reports_sources_that_cannot_be_read() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    let failed = || matches!(refreshed(&home), Err(Error::IndexUnwritable { .. }));
    let mode = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    for folder in [home.tasks_folder("web"), home.projects_folder()] {
        mode(&folder, 0o000);
        assert!(failed(), "{folder:?}");
        mode(&folder, 0o700);
    }
    fs::remove_file(home.ledger_file()).unwrap();
    fs::create_dir(home.ledger_file()).unwrap();
    assert!(failed());
}

/// Actions on different tasks hold different locks, so SQLite keeps their writes apart.
#[test]
fn takes_the_writes_of_eight_processes_at_once() {
    const HOME: &str = "ARGANI_CORE_TEST_INDEX_HOME";
    if let Some(root) = std::env::var_os(HOME) {
        let number: u64 = std::env::var(PROCESS_INDEX).unwrap().parse().unwrap();
        let home = ArganiHome::locate(Some(&root), None).unwrap();
        wait_for_start(&home);
        let locks = patient_locks(&home);
        let guard = task_lock(&locks, number + 1);
        // A writer that waits too long only warns, and a later action fills the index.
        assert!((0..60).any(|_| refresh(&home, &guard).is_ok()));
        return;
    }
    let (_folder, home, directory) = web();
    for text in 0..30 {
        create(&home, &directory, &format!("task {text}"));
    }
    fs::remove_file(home.index_file()).unwrap();
    run_together("takes_the_writes_of_eight_processes", HOME, &home, 8);

    assert_eq!(rows(&home).len(), 30);
}

#[test]
fn never_follows_a_link_out_of_the_home() {
    let (folder, home, directory) = web();
    create(&home, &directory, "a");
    let text = folder.path().join("notes.txt");
    fs::write(&text, "a file of the user").unwrap();
    let other = folder.path().join("other.db");
    Connection::open(&other)
        .unwrap()
        .execute_batch("CREATE TABLE kept (value TEXT)")
        .unwrap();
    let missing = folder.path().join("not-there.db");

    for (index, target) in [&text, &other, &missing].into_iter().enumerate() {
        fs::remove_file(home.index_file()).unwrap();
        symlink(target, home.index_file()).unwrap();
        let before = fs::read(target).ok();

        let (task, warning) = create(&home, &directory, &format!("after {index}"));

        assert!(task.folder.join("request.md").is_file());
        assert!(
            matches!(warning, Some(Error::IndexUnwritable { .. })),
            "{target:?}"
        );
        assert!(read(&home).is_none(), "{target:?}");
        assert_eq!(fs::read(target).ok(), before, "{target:?}");
    }
}

#[test]
fn works_in_a_home_that_is_reached_through_a_link() {
    let (folder, home, directory) = web();
    let link = folder.path().canonicalize().unwrap().join("linked");
    symlink(home.root(), &link).unwrap();
    let linked = ArganiHome::locate(Some(link.as_os_str()), None).unwrap();

    let (_, warning) = create(&linked, &directory, "a");

    assert!(warning.is_none(), "{warning:?}");
    assert_eq!(read(&linked).map(|tasks| tasks.len()), Some(1));
}

#[test]
fn gives_the_tasks_only_while_the_index_matches_the_ledger() -> Result<()> {
    let (_folder, home, directory) = web();
    assert_eq!(read(&home), None);
    create(&home, &directory, "First");
    summarise(&home, &summary("WEB-7"));
    assert_eq!(read(&home), None, "the ledger grew");
    refreshed(&home)?;

    let tasks = read(&home).unwrap();

    let found: Vec<_> = tasks
        .iter()
        .map(|task| (task.code.as_str(), task.folder.as_deref(), task.cancelled))
        .collect();
    assert_eq!(
        found,
        [
            ("WEB-1", Some("01-first"), None),
            ("WEB-7", None, Some(false))
        ]
    );
    assert_eq!(tasks[1].column.as_deref(), Some("Done"));
    assert_eq!(tasks[1].continues_kind, None);
    Ok(())
}

#[test]
fn gives_nothing_from_an_index_that_is_not_the_one_it_writes() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    for damage in [
        "PRAGMA user_version = 99",
        "UPDATE source SET ledger_bytes = 1",
        "UPDATE source SET folders = 'x'",
        "UPDATE task SET continues_kind = 'x'",
        "ALTER TABLE task DROP COLUMN title",
        "DROP TABLE source",
    ] {
        refreshed(&home).unwrap();
        assert!(read(&home).is_some());
        let database = Connection::open(home.index_file()).unwrap();
        database.execute_batch(damage).unwrap();
        drop(database);

        assert_eq!(read(&home), None, "{damage}");
    }
    fs::write(home.index_file(), "not a database").unwrap();
    assert_eq!(read(&home), None);
}

#[test]
fn gives_nothing_after_a_task_that_it_could_not_take_in() -> Result<()> {
    let (_folder, home, directory) = web();
    create(&home, &directory, "First");
    let locks = locks(&home);
    let tasks = home.lock_tasks(&locks, &holder(), "web").unwrap();
    let new = NewTask {
        request: "Second",
        working_directory: &directory,
        project_root: &directory,
        link: NewLink::None,
    };
    let prepared = tasks.prepare(&new)?;
    // Another action reads the ledger with the new number but without the folder.
    refreshed(&home)?;
    let database = Connection::open(home.index_file()).unwrap();
    database.execute_batch("BEGIN IMMEDIATE").unwrap();

    let (_, warning) = prepared.publish()?;

    drop(database);
    assert!(warning.is_some());
    assert_eq!(read(&home), None);
    Ok(())
}

#[test]
fn gives_nothing_while_the_task_folders_are_others_than_it_read() -> Result<()> {
    let (folder, home, directory) = web();
    let (task, _) = create(&home, &directory, "First");
    summarise(&home, &summary("WEB-1"));
    let away = folder.path().join("away");
    fs::rename(&task.folder, &away).unwrap();
    refreshed(&home)?;
    assert_eq!(read(&home).unwrap()[0].folder, None);

    fs::rename(&away, &task.folder).unwrap();

    assert_eq!(read(&home), None);
    Ok(())
}

#[test]
fn gives_nothing_once_a_project_file_reads_otherwise_than_it_did() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "First");
    let file = home.project_file("web");
    let written = fs::read_to_string(&file).unwrap();
    let other = written.replace("\"WEB\"", "\"NEW\"");
    for changed in [Some("{"), Some(other.as_str()), None] {
        refreshed(&home).unwrap();
        assert!(read(&home).is_some());

        match changed {
            Some(content) => fs::write(&file, content).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }

        assert_eq!(read(&home), None, "{changed:?}");
        fs::write(&file, &written).unwrap();
    }
}

#[test]
fn gives_nothing_once_a_project_that_it_does_not_know_has_task_folders() {
    let (folder, home, directory_of_web) = web();
    create(&home, &directory_of_web, "First");
    refreshed(&home).unwrap();
    let api = directory(folder.path(), "api");
    register(&home, "api", "API", &api, json!({})).unwrap();
    // A project without tasks adds no row.
    assert!(read(&home).is_some());

    fs::create_dir_all(home.tasks_folder("api").join("01-new")).unwrap();

    assert_eq!(read(&home), None);
}

#[test]
fn fills_a_database_with_other_tables_anew() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "First");
    refreshed(&home).unwrap();
    let kept = rows(&home);
    let database = Connection::open(home.index_file()).unwrap();
    database
        .execute_batch(
            "DROP TABLE source; CREATE TABLE source (ledger_bytes INTEGER NOT NULL);
            INSERT INTO source VALUES (0); DROP TABLE task; CREATE TABLE task (code TEXT);
            PRAGMA user_version = 1;",
        )
        .unwrap();
    drop(database);
    assert_eq!(read(&home), None);

    refreshed(&home).unwrap();

    assert_eq!(rows(&home), kept);
    assert_eq!(read(&home).map(|tasks| tasks.len()), Some(1));
}

#[test]
fn takes_a_link_that_leads_to_itself_for_nothing() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "First");
    for folder in [home.projects_folder(), home.tasks_folder("web")] {
        symlink("02-loop", folder.join("02-loop")).unwrap();
    }

    refreshed(&home).unwrap();

    let found: Vec<_> = read(&home).unwrap().into_iter().map(|t| t.folder).collect();
    assert_eq!(found, [Some("01-first".to_owned())]);
    assert_eq!(home.projects().unwrap().len(), 1);
    assert_eq!(home.task_folders("web").unwrap().len(), 1);
}

#[test]
fn takes_a_busy_database_for_no_damage() {
    let damaged = |code| {
        let error = rusqlite::ffi::Error::new(code);
        Failure::from(rusqlite::Error::SqliteFailure(error, None)).damage
    };

    assert!(damaged(rusqlite::ffi::SQLITE_CORRUPT));
    assert!(damaged(rusqlite::ffi::SQLITE_NOTADB));
    assert!(!damaged(rusqlite::ffi::SQLITE_BUSY));
}

#[test]
fn keeps_the_index_when_a_folder_cannot_be_read() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    let kept = rows(&home);
    let tasks = home.tasks_folder("web");
    fs::set_permissions(&tasks, fs::Permissions::from_mode(0o000)).unwrap();

    assert!(refreshed(&home).is_err());

    fs::set_permissions(&tasks, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(rows(&home), kept);
}

#[test]
fn reads_the_sources_only_after_it_holds_the_database() {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    fs::remove_file(home.ledger_file()).unwrap();
    fs::create_dir(home.ledger_file()).unwrap();
    let database = Connection::open(home.index_file()).unwrap();
    database.execute_batch("BEGIN IMMEDIATE").unwrap();

    let outcome = refreshed(&home);

    // A source read before the lock would be the failure that is reported.
    let Err(Error::IndexUnwritable { source, .. }) = outcome else {
        panic!("{outcome:?}");
    };
    assert_eq!(source.to_string(), "database is locked");
}

#[test]
fn drops_a_task_whose_prefix_no_folder_has() -> Result<()> {
    let (_folder, home, directory) = web();
    create(&home, &directory, "a");
    summarise(&home, &summary("OLD-1"));

    refreshed(&home)?;

    let codes: Vec<_> = read(&home).unwrap().into_iter().map(|t| t.code).collect();
    assert_eq!(codes, ["OLD-1", "WEB-1"]);
    Ok(())
}
