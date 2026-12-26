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
