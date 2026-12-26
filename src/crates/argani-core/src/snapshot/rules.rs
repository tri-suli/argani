//! Which files of a project belong to its snapshot (FR-TEC-006 point 4).

use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use argani_platform::file::path_bytes;
use ignore::WalkBuilder;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::{Error, Result};

/// Apply only to a project without an ignore file of its own.
const DEFAULT_PATTERNS: [&str; 9] = [
    "node_modules/",
    ".venv/",
    "venv/",
    "__pycache__/",
    "target/",
    "dist/",
    "build/",
    ".cache/",
    ".DS_Store",
];
const IGNORE_FILE: &str = ".gitignore";

struct Rules {
    root: PathBuf,
    /// `snapshotIgnore` of the project.
    project: Option<Gitignore>,
    defaults: Option<Gitignore>,
    /// The ignore file of every folder seen so far.
    folders: Mutex<HashMap<PathBuf, Option<Gitignore>>>,
}

/// A pattern that is not valid matches nothing, as git reads it.
fn matcher<'a>(folder: &Path, lines: impl IntoIterator<Item = &'a str>) -> Option<Gitignore> {
    let mut builder = GitignoreBuilder::new(folder);
    for line in lines {
        let _ = builder.add_line(None, line);
    }
    builder.build().ok()
}

/// `true` or `false` when a pattern decides, `None` when none matches.
fn decides(matcher: &Option<Gitignore>, path: &Path, is_folder: bool) -> Option<bool> {
    let found = matcher.as_ref()?.matched(path, is_folder);
    (!found.is_none()).then(|| found.is_ignore())
}

/// Only a regular file is an ignore file: a symbolic link is not followed.
pub(super) fn has_ignore_file(folder: &Path) -> bool {
    fs::symlink_metadata(folder.join(IGNORE_FILE)).is_ok_and(|found| found.is_file())
}

fn ignore_file(folder: &Path) -> Option<Gitignore> {
    if !has_ignore_file(folder) {
        return None;
    }
    // One that cannot be read also fails the copy or the comparison of that file.
    let bytes = fs::read(folder.join(IGNORE_FILE)).unwrap_or_default();
    let text = String::from_utf8_lossy(&bytes);
    matcher(folder, text.trim_start_matches('\u{feff}').lines())
}

impl Rules {
    fn ignores(&self, path: &Path, is_folder: bool) -> bool {
        if path.file_name().is_some_and(|name| name == ".git") {
            return true;
        }
        if let Some(ignored) = decides(&self.project, path, is_folder) {
            return ignored;
        }
        let mut folders = self.folders.lock().unwrap_or_else(PoisonError::into_inner);
        // The deepest folder decides first.
        for folder in path.ancestors().skip(1) {
            let rules = folders
                .entry(folder.to_owned())
                .or_insert_with(|| ignore_file(folder));
            if let Some(ignored) = decides(rules, path, is_folder) {
                return ignored;
            }
            if folder == self.root {
                break;
            }
        }
        decides(&self.defaults, path, is_folder).unwrap_or(false)
    }
}

/// A file or symbolic link of the project.
pub(super) struct Found {
    /// Relative to the root of the project, with `/` between the parts.
    pub path: Vec<u8>,
    pub metadata: Metadata,
}

/// Every file and symbolic link that is not ignored, ordered by the bytes of its path. An
/// ignored folder is not entered, so nothing below it can come back.
pub(super) fn walk(
    root: &Path,
    snapshot_ignore: &[String],
    default_ignore: bool,
) -> Result<Vec<Found>> {
    let rules = Arc::new(Rules {
        root: root.to_owned(),
        project: matcher(root, snapshot_ignore.iter().map(String::as_str)),
        defaults: default_ignore
            .then(|| matcher(root, DEFAULT_PATTERNS))
            .flatten(),
        folders: Mutex::default(),
    });
    let mut builder = WalkBuilder::new(root);
    builder
        .standard_filters(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            let is_folder = entry.file_type().is_some_and(|kind| kind.is_dir());
            entry.depth() == 0 || !rules.ignores(entry.path(), is_folder)
        });
    let failed = |error: ignore::Error| Error::Io {
        file: root.display().to_string(),
        source: io::Error::other(error),
    };
    let mut found = Vec::new();
    for entry in builder.build() {
        let entry = entry.map_err(failed)?;
        let metadata = entry.metadata().map_err(failed)?;
        // Folders, pipes, and sockets are not recorded.
        if !metadata.is_file() && !metadata.is_symlink() {
            continue;
        }
        let relative = entry.path().strip_prefix(root).unwrap_or(entry.path());
        found.push(Found {
            path: path_bytes(relative).to_vec(),
            metadata,
        });
    }
    found.sort_by(|one, other| one.path.cmp(&other.path));
    Ok(found)
}
