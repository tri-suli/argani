use std::fs;
use std::path::{Path, PathBuf};

use argani_messages::key;
use serde_json::json;

use super::*;
use crate::home::testing::{directory, holder, home, locks, register};
use crate::home::{ArganiHome, Error, NewLink, NewTask, SplitReason, TaskData};

/// Project `web` whose last task is `WEB-14`.
fn web() -> (tempfile::TempDir, ArganiHome, PathBuf) {
    let (folder, home) = home();
    let directory = directory(folder.path(), "web");
    register(&home, "web", "WEB", &directory, json!({})).unwrap();
    fs::create_dir_all(home.tasks_folder("web").join("13-x")).unwrap();
    create(&home, &directory, "origin");
    (folder, home, directory)
}

fn create(home: &ArganiHome, directory: &Path, text: &str) -> FoundTask {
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

fn origin() -> TaskCode {
    TaskCode::parse("WEB-14").unwrap()
}

fn part(index: u32, description: &str, after: &[SplitAfter]) -> SplitPart {
    SplitPart {
        index,
        description: description.to_owned(),
        reason: SplitReason::AcLimit,
        after: after.to_vec(),
    }
}

/// Splits `WEB-14` and returns `code split-index after` of every created task.
fn split(home: &ArganiHome, directory: &Path, parts: &[SplitPart]) -> Result<Vec<String>> {
    let locks = locks(home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    let cancelled = |folder: &Path| folder.join("cancel.md").is_file();
    let created = tasks.create_parts(&origin(), parts, directory, directory, &cancelled)?;
    Ok(created
        .iter()
        .map(|task| summary(&task.folder, &task.code))
        .collect())
}

fn summary(folder: &Path, code: &TaskCode) -> String {
    let data = TaskData::read(folder, code).unwrap();
    assert_eq!(data.split_from.as_deref(), Some("WEB-14"));
    assert_eq!(data.split_reason, Some(SplitReason::AcLimit));
    format!("{code} {} {:?}", data.split_index.unwrap(), data.after)
}

fn count(home: &ArganiHome) -> usize {
    home.task_folders("web").unwrap().len()
}

#[test]
fn creates_the_parts_with_their_links_and_only_once() -> Result<()> {
    let (_folder, home, directory) = web();
    let parts = [
        part(2, "second", &[SplitAfter::Origin]),
        part(3, "third", &[SplitAfter::Part(2), SplitAfter::Part(9)]),
    ];
    assert_eq!(home.next_split_index("web", &origin())?, 2);

    let created = split(&home, &directory, &parts)?;

    assert_eq!(created, ["WEB-15 2 [\"WEB-14\"]", "WEB-16 3 [\"WEB-15\"]"]);
    assert_eq!(home.next_split_index("web", &origin())?, 4);
    let renamed = [part(2, "other words", &[]), part(3, "third", &[])];
    assert_eq!(split(&home, &directory, &renamed)?, Vec::<String>::new());
    assert_eq!(count(&home), 4);
    Ok(())
}

// req: FR-BRD-011 AC 3
#[test]
fn creates_in_the_order_of_the_links() -> Result<()> {
    let (_folder, home, directory) = web();
    let parts = [
        part(2, "second", &[SplitAfter::Part(3)]),
        part(3, "third", &[]),
    ];

    let created = split(&home, &directory, &parts)?;

    assert_eq!(created, ["WEB-15 3 []", "WEB-16 2 [\"WEB-15\"]"]);
    Ok(())
}

#[test]
fn refuses_a_circular_order_without_creating_a_task() {
    let (_folder, home, directory) = web();
    let parts = [
        part(2, "a", &[SplitAfter::Part(3)]),
        part(3, "b", &[SplitAfter::Part(4)]),
        part(4, "c", &[SplitAfter::Part(3)]),
    ];

    let error = split(&home, &directory, &parts).err();

    assert!(
        matches!(&error, Some(Error::SplitOrderCycle { cycle, .. }) if cycle == &[3, 4]),
        "{error:?}"
    );
    assert_eq!(error.and_then(|e| e.key()), Some(key::SPLIT_ORDER_CYCLE));
    assert_eq!(count(&home), 2);
    assert!(split_order(&origin(), &parts).is_err());
}

// req: FR-BRD-011 AC 5
#[test]
fn skips_a_part_whose_description_an_earlier_part_has() -> Result<()> {
    let (_folder, home, directory) = web();
    split(&home, &directory, &[part(2, "Export  data", &[])])?;

    let parts = [
        part(3, "Export\ndata", &[]),
        part(4, "new", &[SplitAfter::Part(3)]),
    ];
    let created = split(&home, &directory, &parts)?;

    assert_eq!(created, ["WEB-16 4 [\"WEB-15\"]"]);
    Ok(())
}

// req: FR-BRD-011 AC 7
#[test]
fn skips_a_part_whose_slug_another_task_has() -> Result<()> {
    let (_folder, home, directory) = web();
    fs::remove_dir(home.tasks_folder("web").join("13-x")).unwrap();
    let other = create(&home, &directory, "Perbaiki ekspor CSV!");
    let parts = [
        part(2, "perbaiki ekspor csv", &[]),
        part(3, "next", &[SplitAfter::Part(2)]),
    ];

    let created = split(&home, &directory, &parts)?;

    assert_eq!(created, [format!("WEB-16 3 [\"{}\"]", other.code)]);
    Ok(())
}

// req: FR-BRD-011 AC 8
#[test]
fn stops_at_a_part_whose_slug_a_cancelled_task_has() {
    let (_folder, home, directory) = web();
    let cancelled = create(&home, &directory, "Perbaiki ekspor CSV");
    fs::write(cancelled.folder.join("cancel.md"), "# Cancelled").unwrap();
    let parts = [
        part(2, "other", &[]),
        part(3, "Perbaiki ekspor CSV", &[SplitAfter::Part(2)]),
    ];

    // A cancelled task with the same description but without `splitFrom` is not an earlier part.
    let error = split(&home, &directory, &parts).err();

    assert!(
        matches!(&error, Some(Error::TaskExists { task, slug }) if *task == cancelled.code && slug == "perbaiki-ekspor-csv"),
        "{error:?}"
    );
    assert_eq!(count(&home), 4);
    assert!(home.find_task("other", Some("web")).is_ok());
}

#[test]
fn passes_on_what_stops_a_part() {
    let (_folder, home, directory) = web();

    let error = split(&home, &directory, &[part(2, "!!!", &[])]).err();

    assert!(matches!(error, Some(Error::SlugNotDerivable)));
}
