//! Helpers for the unit tests of this module.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use argani_platform::lock::{ActionLocks, Holder};
use serde_json::{Map, Value, json};

use super::{ArganiHome, Project, Result};

/// A temporary folder and an Argani home inside it that does not exist yet.
pub fn home() -> (tempfile::TempDir, ArganiHome) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap().join("home");
    let home = ArganiHome::locate(Some(root.as_os_str()), None).unwrap();
    (folder, home)
}

/// Every file and folder below `folder` with its content.
pub fn tree(folder: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = BTreeMap::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(tree(&path));
            found.insert(path, Vec::new());
        } else {
            found.insert(path.clone(), fs::read(&path).unwrap());
        }
    }
    found
}

pub fn locks(home: &ArganiHome) -> ActionLocks {
    ActionLocks::new(home.root())
}

/// Locks for a process of `run_together`: how long a busy machine makes it wait is not tested.
pub fn patient_locks(home: &ArganiHome) -> ActionLocks {
    locks(home).with_wait_limit(std::time::Duration::from_secs(120))
}

pub fn holder() -> Holder {
    Holder {
        pid: std::process::id(),
        action: "test".to_owned(),
        task: None,
        session: None,
        since: "2026-12-12T09:30:00.000Z".to_owned(),
    }
}

/// Creates `<folder>/w/<name>` and returns its real path.
pub fn directory(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join("w").join(name);
    fs::create_dir_all(&path).unwrap();
    path.canonicalize().unwrap()
}

/// Registers a project with the default `verifyCommand` and the settings of `extra`.
pub fn register(
    home: &ArganiHome,
    name: &str,
    prefix: &str,
    directory: &Path,
    extra: Value,
) -> Result<Project> {
    let mut settings = Map::from_iter([("verifyCommand".to_owned(), json!("none"))]);
    settings.extend(extra.as_object().cloned().unwrap_or_default());
    home.register_project(&locks(home), &holder(), name, prefix, directory, settings)
}

/// Tells which of the processes of `run_together` this one is.
pub const PROCESS_INDEX: &str = "ARGANI_CORE_TEST_PROCESS_INDEX";
const START: &str = "start";
const READY: &str = "ready-";

/// What the lock recorder saw of the processes of `run_together`.
pub fn access_log(home: &ArganiHome) -> PathBuf {
    home.root().parent().unwrap().join("access.jsonl")
}

/// In a child of `run_together`: reports ready and waits until all of them are.
pub fn wait_for_start(home: &ArganiHome) {
    let signals = home.root().parent().unwrap();
    fs::write(signals.join(format!("{READY}{}", std::process::id())), "").unwrap();
    while !signals.join(START).exists() {
        std::thread::yield_now();
    }
}

/// Runs the test `filter` in `count` processes that start their work at the same time, each with
/// the root of `home` in `variable`.
pub fn run_together(filter: &str, variable: &str, home: &ArganiHome, count: usize) {
    let signals = home.root().parent().unwrap();
    let mut children: Vec<_> = (0..count)
        .map(|index| {
            std::process::Command::new(std::env::current_exe().unwrap())
                // Its panic goes to standard error, because its own test output is dropped.
                .args([
                    filter,
                    "--test-threads=1",
                    "--nocapture",
                    "--include-ignored",
                ])
                .env(variable, home.root())
                .env(PROCESS_INDEX, index.to_string())
                .env("ARGANI_TEST_ACCESS_LOG", access_log(home))
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    let ready = || {
        let names = fs::read_dir(signals).unwrap().flatten();
        names
            .filter(|entry| entry.file_name().to_string_lossy().starts_with(READY))
            .count()
    };
    while ready() < count {
        for child in &mut children {
            assert_eq!(child.try_wait().unwrap(), None);
        }
        std::thread::yield_now();
    }
    fs::write(signals.join(START), "").unwrap();
    // All of them end before the temporary home can be removed.
    let statuses: Vec<_> = children.iter_mut().map(|c| c.wait().unwrap()).collect();
    assert!(
        statuses.iter().all(|status| status.success()),
        "{statuses:?}"
    );
}
