//! Directory comparison (FR-QAS-009): content, permissions, and the list of files.

use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Content {
    Folder,
    File(Vec<u8>),
    /// The target of a symbolic link; links are never followed.
    Link(PathBuf),
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub mode: u32,
    pub content: Content,
}

/// Every entry by its path below the root; the root itself has the empty path.
pub type Snapshot = BTreeMap<PathBuf, Entry>;

#[derive(Debug, PartialEq, Eq)]
pub enum Change {
    Added(PathBuf),
    Removed(PathBuf),
    Modified(PathBuf),
}

impl Change {
    pub fn path(&self) -> &Path {
        match self {
            Self::Added(path) | Self::Removed(path) | Self::Modified(path) => path,
        }
    }
}

pub fn snapshot(root: &Path) -> Snapshot {
    let mut entries = Snapshot::new();
    let mut pending = vec![PathBuf::new()];
    while let Some(relative) = pending.pop() {
        let path = root.join(&relative);
        let data = fs::symlink_metadata(&path).unwrap();
        let content = if data.is_symlink() {
            Content::Link(fs::read_link(&path).unwrap())
        } else if data.is_dir() {
            for found in fs::read_dir(&path).unwrap() {
                pending.push(relative.join(found.unwrap().file_name()));
            }
            Content::Folder
        } else if data.is_file() {
            Content::File(fs::read(&path).unwrap())
        } else {
            Content::Other
        };
        let mode = data.permissions().mode();
        entries.insert(relative, Entry { mode, content });
    }
    entries
}

pub fn changes(before: &Snapshot, after: &Snapshot) -> Vec<Change> {
    let removed_or_modified = before
        .iter()
        .filter_map(|(path, entry)| match after.get(path) {
            None => Some(Change::Removed(path.clone())),
            Some(now) => (now != entry).then(|| Change::Modified(path.clone())),
        });
    let added = after
        .keys()
        .filter(|path| !before.contains_key(*path))
        .map(|path| Change::Added(path.clone()));
    removed_or_modified.chain(added).collect()
}

/// The changes that are not at or below one of the `allowed` paths. Allowing a path allows
/// everything below it, but not a change of the folders above it. An empty path is refused: it
/// would allow everything.
pub fn unexpected(changes: Vec<Change>, allowed: &[&Path]) -> Vec<Change> {
    assert!(
        allowed.iter().all(|path| !path.as_os_str().is_empty()),
        "an allowed path is empty"
    );
    changes
        .into_iter()
        .filter(|change| !allowed.iter().any(|path| change.path().starts_with(path)))
        .collect()
}

/// Copies a folder of regular files, folders, and links, with their permissions.
pub fn copy(from: &Path, to: &Path) {
    let entries = snapshot(from);
    // Parents sort before their children.
    for (relative, entry) in &entries {
        let target = to.join(relative);
        match &entry.content {
            Content::Folder => fs::create_dir_all(&target).unwrap(),
            Content::File(_) => {
                fs::copy(from.join(relative), &target).unwrap();
            }
            Content::Link(destination) => symlink(destination, &target).unwrap(),
            Content::Other => panic!("cannot copy {}", relative.display()),
        }
    }
    // Folders get their permissions when their content is there, children before parents.
    for (relative, entry) in entries.iter().rev() {
        if entry.content == Content::Folder {
            let mode = fs::Permissions::from_mode(entry.mode);
            fs::set_permissions(to.join(relative), mode).unwrap();
        }
    }
}
