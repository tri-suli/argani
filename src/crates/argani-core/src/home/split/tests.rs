use std::fs;
use std::os::unix::fs::PermissionsExt;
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
    tasks.prepare(&new).unwrap().publish().unwrap().0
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
        .tasks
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
        part(3, "third", &[SplitAfter::Part(2)]),
    ];
    let renumbered = home.number_parts("web", &origin(), &parts)?;
    assert_eq!(renumbered, parts);

    let created = split(&home, &directory, &parts)?;

    assert_eq!(created, ["WEB-15 2 [\"WEB-14\"]", "WEB-16 3 [\"WEB-15\"]"]);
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

#[test]
fn refuses_two_parts_with_one_slug_without_creating_a_task() {
    let (_folder, home, directory) = web();
    let long = "a".repeat(60);
    let pairs = [
        ("Export data", "Export data"),
        ("Export data", "export: DATA!"),
        (&format!("{long} first"), &format!("{long} second")),
    ];
    for (first, second) in pairs {
        let parts = [
            part(2, "other", &[]),
            part(3, first, &[]),
            part(4, second, &[]),
        ];

        let numbered = home.number_parts("web", &origin(), &parts).err();
        let created = split(&home, &directory, &parts).err();

        for error in [numbered, created] {
            assert!(
                matches!(&error, Some(Error::SplitSlugShared { parts: [3, 4], .. })),
                "{error:?}"
            );
        }
        assert_eq!(count(&home), 2);
    }
}

// req: FR-BRD-011 AC 5
#[test]
fn skips_a_part_whose_description_an_earlier_part_has() -> Result<()> {
    let (_folder, home, directory) = web();
    split(&home, &directory, &[part(2, "Export  data", &[])])?;
    // Cancelled, so that only its description lets the new report pass over it.
    let earlier = home.find_task("WEB-15", None)?;
    fs::write(earlier.folder.join("cancel.md"), "# Cancelled").unwrap();

    let report = [
        part(2, "Export\ndata", &[]),
        part(3, "new", &[SplitAfter::Part(2)]),
    ];
    let numbered = home.number_parts("web", &origin(), &report)?;
    let created = split(&home, &directory, &numbered)?;

    assert_eq!(created, ["WEB-16 3 [\"WEB-15\"]"]);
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

// req: FR-BRD-011 AC 4
#[test]
fn continues_the_numbers_after_a_revision() -> Result<()> {
    let (_folder, home, directory) = web();
    split(&home, &directory, &[part(2, "a", &[]), part(3, "b", &[])])?;

    let numbered = home.number_parts("web", &origin(), &[part(2, "other", &[])])?;

    assert_eq!(split(&home, &directory, &numbered)?, ["WEB-17 4 []"]);
    Ok(())
}

#[test]
fn refuses_a_new_part_after_the_largest_number() -> Result<()> {
    let (_folder, home, directory) = web();
    let last = part(u32::MAX - 1, "a", &[]);
    split(&home, &directory, &[last])?;
    let number = |parts: &[SplitPart]| home.number_parts("web", &origin(), parts);

    let numbered = number(&[part(2, "b", &[])])?;
    let refused = number(&[part(2, "b", &[]), part(3, "c", &[])]);

    assert_eq!(numbered[0].index, u32::MAX);
    assert!(matches!(
        refused,
        Err(Error::SplitReportInvalid { index: 3, .. })
    ));
    Ok(())
}

// The numbering half of FR-BRD-011 AC 6; the damaged `split` entry belongs to the history.
#[test]
fn gives_an_earlier_part_its_number_again_and_maps_the_links() -> Result<()> {
    let (_folder, home, directory) = web();
    split(&home, &directory, &[part(2, "a  b", &[])])?;
    let report = [
        part(2, "new", &[SplitAfter::Part(3), SplitAfter::Origin]),
        part(3, "a\nb", &[]),
        part(4, "c", &[]),
    ];

    let numbered = home.number_parts("web", &origin(), &report)?;

    let expected = [
        part(3, "new", &[SplitAfter::Part(2), SplitAfter::Origin]),
        part(2, "a\nb", &[]),
        part(4, "c", &[]),
    ];
    assert_eq!(numbered, expected);
    assert_eq!(
        split(&home, &directory, &numbered)?,
        ["WEB-16 3 [\"WEB-15\", \"WEB-14\"]", "WEB-17 4 []"]
    );
    Ok(())
}

#[test]
fn counts_the_damaged_ledger_lines_of_the_creations() -> Result<()> {
    let (_folder, home, directory) = web();
    let mut ledger = fs::read_to_string(home.ledger_file()).unwrap();
    ledger.push_str("{\"cut\n");
    fs::write(home.ledger_file(), ledger).unwrap();
    let locks = locks(&home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    let parts = [part(2, "a", &[]), part(3, "b", &[])];

    let created = tasks.create_parts(&origin(), &parts, &directory, &directory, &|_| false)?;

    assert_eq!((created.tasks.len(), created.skipped_lines), (2, 1));
    Ok(())
}

#[test]
fn names_a_task_to_wait_for_only_once() -> Result<()> {
    let (_folder, home, directory) = web();
    // Part 2 has the slug of the origin itself, so the origin stands for it.
    let parts = [
        part(2, "Origin!", &[]),
        part(3, "next", &[SplitAfter::Origin, SplitAfter::Part(2)]),
    ];

    let created = split(&home, &directory, &parts)?;

    assert_eq!(created, ["WEB-15 3 [\"WEB-14\"]"]);
    Ok(())
}

#[test]
fn numbers_no_part_after_the_last_number() -> Result<()> {
    let (_folder, home, directory) = web();
    split(&home, &directory, &[part(u32::MAX, "a", &[])])?;

    let numbered = home.number_parts("web", &origin(), &[part(2, "b", &[])]);

    assert!(matches!(
        numbered,
        Err(Error::SplitReportInvalid { index: 2, .. })
    ));
    Ok(())
}

#[test]
fn reports_an_index_that_could_not_follow_the_parts() -> Result<()> {
    let (_folder, home, directory) = web();
    fs::set_permissions(home.index_file(), fs::Permissions::from_mode(0o400)).unwrap();
    let locks = locks(&home);
    let tasks = home.lock_tasks(&locks, &holder(), "web")?;
    let parts = [part(2, "second", &[])];

    let created = tasks.create_parts(&origin(), &parts, &directory, &directory, &|_| false)?;

    assert_eq!(created.tasks.len(), 1);
    assert!(matches!(
        created.index_warning,
        Some(Error::IndexUnwritable { .. })
    ));
    Ok(())
}
