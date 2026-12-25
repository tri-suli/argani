//! The sample projects have to be the same after the tests as before them (PRD-14 FR-QAS-004).

use std::collections::{BTreeMap, BTreeSet};
use std::fs::Permissions;
use std::path::{Path, PathBuf};

/// Every entry below a folder with its type, permissions, and content.
pub type Snapshot = BTreeMap<PathBuf, (Permissions, Vec<u8>)>;

pub fn snapshot(folder: &Path) -> Snapshot {
    let mut found = Snapshot::new();
    walk(folder, folder, &mut found);
    found
}

fn walk(top: &Path, folder: &Path, found: &mut Snapshot) {
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        let path = entry.path();
        let Ok(metadata) = path.symlink_metadata() else {
            continue;
        };
        let content = if metadata.is_dir() {
            walk(top, &path, found);
            Vec::new()
        } else if metadata.is_symlink() {
            let target = std::fs::read_link(&path).unwrap_or_default();
            target.into_os_string().into_encoded_bytes()
        } else {
            std::fs::read(&path).unwrap_or_default()
        };
        let name = path.strip_prefix(top).unwrap_or(&path).to_path_buf();
        found.insert(name, (metadata.permissions(), content));
    }
}

/// The entries that were added, removed, or altered.
pub fn changed(before: &Snapshot, after: &Snapshot) -> Vec<PathBuf> {
    let names: BTreeSet<&PathBuf> = before.keys().chain(after.keys()).collect();
    names
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name))
        .cloned()
        .collect()
}
