//! Helpers for the unit tests of this module.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::ArganiHome;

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
