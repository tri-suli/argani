//! Which files of a project belong to its snapshot (FR-TEC-006 point 4).

use std::collections::HashMap;
use std::fs::Metadata;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use argani_platform::file::{Entry, open_within, path_bytes};
use ignore::WalkBuilder;
use ignore::gitignore::{Gitignore, GitignoreBuilder};

use super::{Result, at};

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
    /// The first ignore file that could not be read.
    unreadable: Mutex<Option<(PathBuf, io::Error)>>,
}

/// A pattern that is not valid matches nothing, as git reads it.
fn matcher<'a>(folder: &Path, lines: impl IntoIterator<Item = &'a str>) -> Option<Gitignore> {
    let mut builder = GitignoreBuilder::new(folder);
    for line in lines {
        let _ = builder.add_line(None, &literal_braces(line));
    }
    builder.build().ok()
}

/// git reads `{` and `}` as themselves; `ignore` would take them for alternatives.
fn literal_braces(line: &str) -> String {
    let mut pattern = String::with_capacity(line.len());
    let (mut escaped, mut in_class) = (false, false);
    for character in line.chars() {
        if !escaped && !in_class && matches!(character, '{' | '}') {
            pattern.push('\\');
        }
        in_class = match character {
            '[' if !escaped => true,
            ']' if !escaped => false,
            _ => in_class,
        };
        escaped = !escaped && character == '\\';
        pattern.push(character);
    }
    pattern
}

/// `true` or `false` when a pattern decides, `None` when none matches.
fn decides(matcher: &Option<Gitignore>, path: &Path, is_folder: bool) -> Option<bool> {
    let found = matcher.as_ref()?.matched(path, is_folder);
    (!found.is_none()).then(|| found.is_ignore())
}

/// The text of the ignore file of a folder. Only a regular file is one: a link is not followed,
/// neither as the file nor on the way to it.
fn ignore_text(root: &Path, folder: &Path) -> io::Result<Option<String>> {
    let relative = folder
        .strip_prefix(root)
        .unwrap_or(folder)
        .join(IGNORE_FILE);
    let Some(Entry::File(mut file, _)) = open_within(root, &relative)? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    let read = file.read_to_end(&mut bytes);
    read.map(|_| Some(String::from_utf8_lossy(&bytes).into_owned()))
}

pub(super) fn has_ignore_file(root: &Path) -> Result<bool> {
    ignore_text(root, root)
        .map(|text| text.is_some())
        .map_err(at(&root.join(IGNORE_FILE)))
}

impl Rules {
    fn ignore_file(&self, folder: &Path) -> Option<Gitignore> {
        match ignore_text(&self.root, folder) {
            Ok(text) => {
                let text = text?;
                matcher(folder, text.trim_start_matches('\u{feff}').lines())
            }
            Err(error) => {
                let mut first = self
                    .unreadable
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                first.get_or_insert((folder.join(IGNORE_FILE), error));
                None
            }
        }
    }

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
                .or_insert_with(|| self.ignore_file(folder));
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

/// The file or folder that the walk could not list.
pub(super) fn path_of(error: &ignore::Error) -> Option<&Path> {
    match error {
        ignore::Error::WithPath { path, .. } => Some(path),
        ignore::Error::WithDepth { err, .. } => path_of(err),
        _ => None,
    }
}

/// Every file and symbolic link that is not ignored, ordered by the bytes of its path. An
/// ignored folder is not entered, so nothing below it can come back.
pub(super) fn walk(
    root: &Path,
    snapshot_ignore: &[String],
    default_ignore: bool,
    recorded: &dyn Fn(&[u8]) -> bool,
    check: &mut dyn FnMut() -> Result<()>,
) -> Result<Vec<Found>> {
    let rules = Arc::new(Rules {
        root: root.to_owned(),
        project: matcher(root, snapshot_ignore.iter().map(String::as_str)),
        defaults: default_ignore
            .then(|| matcher(root, DEFAULT_PATTERNS))
            .flatten(),
        folders: Mutex::default(),
        unreadable: Mutex::default(),
    });
    let seen = Arc::clone(&rules);
    let mut builder = WalkBuilder::new(root);
    builder
        .standard_filters(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            let is_folder = entry.file_type().is_some_and(|kind| kind.is_dir());
            entry.depth() == 0 || !rules.ignores(entry.path(), is_folder)
        });
    let mut found = Vec::new();
    for entry in builder.build() {
        check()?;
        let listed = entry.and_then(|entry| entry.metadata().map(|metadata| (entry, metadata)));
        let (entry, metadata) = match listed {
            Ok(listed) => listed,
            // Gone since its folder was listed.
            Err(error)
                if error
                    .io_error()
                    .is_some_and(|cause| cause.kind() == io::ErrorKind::NotFound) =>
            {
                continue;
            }
            Err(error) => {
                let file = path_of(&error).unwrap_or(root).to_owned();
                // A recorded path that is now a folder nobody can list is gone, not an error.
                let relative = file.strip_prefix(root).unwrap_or(&file);
                if recorded(path_bytes(relative)) {
                    continue;
                }
                return Err(at(&file)(io::Error::other(error)));
            }
        };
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
    let mut unreadable = seen
        .unreadable
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some((file, error)) = unreadable.take() {
        return Err(at(&file)(error));
    }
    found.sort_by(|one, other| one.path.cmp(&other.path));
    Ok(found)
}
