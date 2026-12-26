//! The read model of one task folder (FR-ARC-003) and the files that actions name (FR-ARC-024).

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::ArganiHome;
use super::error::{Result, at};
use super::history::HISTORY_FILE;
use super::task_data::TASK_FILE;

/// The files of the board in a task folder. No stage and no check depends on them (FR-BRD-022).
const BOARD_FILES: [&str; 3] = [TASK_FILE, HISTORY_FILE, "ratings.jsonl"];

/// The artifacts of one task, read without a lock. Names are relative and use `/`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TaskSnapshot {
    /// The content of every file; `None` when it cannot be read.
    pub files: BTreeMap<String, Option<Vec<u8>>>,
    pub folders: BTreeSet<String>,
    /// The names that start with a dot and the symlinks. They are not read; only the audit
    /// looks at them.
    pub others: BTreeSet<String>,
}

/// The content of a listed file; nothing when it moved away while the folder was read.
fn content_of(path: &Path) -> Option<Option<Vec<u8>>> {
    match fs::read(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        content => Some(content.ok()),
    }
}

impl TaskSnapshot {
    /// The number of the last finished revision, 0 without one.
    pub fn revision(&self) -> u32 {
        self.files
            .keys()
            .filter_map(|name| {
                let number = name.strip_prefix("revisions/")?;
                number.strip_suffix("/revise-note.md")?.parse().ok()
            })
            .max()
            .unwrap_or(0)
    }

    /// Reads a task folder. Names that start with a dot and symlinks are not artifacts.
    pub fn read(folder: &Path) -> Result<Self> {
        let mut snapshot = Self::default();
        snapshot.add(folder, "")?;
        Ok(snapshot)
    }

    /// Adds what is under `folder`; `false` when a subfolder moved away while it was read.
    fn add(&mut self, folder: &Path, prefix: &str) -> Result<bool> {
        let entries: io::Result<Vec<_>> = fs::read_dir(folder).and_then(|entries| {
            entries
                .map(|entry| entry.and_then(|entry| entry.file_type().map(|kind| (kind, entry))))
                .collect()
        });
        let entries = match entries {
            Err(error) if !prefix.is_empty() && error.kind() == io::ErrorKind::NotFound => {
                return Ok(false);
            }
            entries => entries.map_err(at(folder))?,
        };
        for (kind, entry) in entries {
            let own = entry.file_name().to_string_lossy().into_owned();
            if prefix.is_empty() && BOARD_FILES.contains(&own.as_str()) {
                continue;
            }
            let path = entry.path();
            let name = format!("{prefix}{own}");
            if own.starts_with('.') || kind.is_symlink() {
                self.others.insert(name);
            } else if kind.is_dir() {
                let present = self.add(&path, &format!("{name}/"))?;
                self.folders.extend(present.then_some(name));
            } else if kind.is_file() {
                self.files
                    .extend(content_of(&path).map(|content| (name, content)));
            }
        }
        Ok(true)
    }
}

impl ArganiHome {
    /// Whether an argument of an action is a path, which is never read (FR-ARC-024).
    pub fn is_path_argument(&self, argument: &str) -> bool {
        argument.starts_with(['/', '~'])
            || argument.contains(['$', '`'])
            || argument.split('/').any(|part| part == ".." || part == ".")
            || argument.contains(&*self.root().to_string_lossy())
    }

    /// The path of the file `name` inside a task folder; `None` when `name` is not a relative
    /// file name with `/` as its only separator, or a part of it is a symlink.
    pub fn task_file(&self, folder: &Path, name: &str) -> Option<PathBuf> {
        let valid = !self.is_path_argument(name)
            && !name.contains(['\\', '\0', '\n', '\r'])
            && name.split('/').all(|part| !part.is_empty());
        let mut path = folder.to_owned();
        let usable = valid
            && name.split('/').all(|part| {
                path.push(part);
                !path.is_symlink()
            });
        usable.then_some(path)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::path::Path;

    use super::*;
    use crate::home::Error;
    use crate::home::testing::home;

    fn write(folder: &Path, name: &str, content: &str) {
        let path = folder.join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    #[test]
    fn holds_the_artifacts_and_none_of_the_board_files() {
        let folder = tempfile::tempdir().unwrap();
        let task = folder.path();
        for name in [
            "request.md",
            "review/round-1/review-code.md",
            "notes/task.json",
            "task.json",
            "history.jsonl",
            "ratings.jsonl",
            ".tmp-1-ab",
            ".hidden/a.md",
        ] {
            write(task, name, name);
        }
        fs::create_dir_all(task.join("review/round-2")).unwrap();
        symlink("/etc/hostname", task.join("spec.md")).unwrap();
        write(task, "plan.md", "secret");
        fs::set_permissions(task.join("plan.md"), fs::Permissions::from_mode(0o000)).unwrap();

        let snapshot = TaskSnapshot::read(task).unwrap();

        let files: Vec<_> = snapshot
            .files
            .iter()
            .map(|(name, content)| (name.as_str(), content.as_deref()))
            .collect();
        let expected: [(&str, Option<&[u8]>); 4] = [
            ("notes/task.json", Some(b"notes/task.json")),
            ("plan.md", None),
            ("request.md", Some(b"request.md")),
            (
                "review/round-1/review-code.md",
                Some(b"review/round-1/review-code.md"),
            ),
        ];
        assert_eq!(files, expected);
        let folders: Vec<_> = snapshot.folders.iter().map(String::as_str).collect();
        assert_eq!(
            folders,
            ["notes", "review", "review/round-1", "review/round-2"]
        );
    }

    #[test]
    fn passes_over_a_folder_that_moved_away_but_not_the_task_folder() {
        let folder = tempfile::tempdir().unwrap();
        let gone = folder.path().join("gone");

        assert!(TaskSnapshot::default().add(&gone, "review/").is_ok());
        assert!(TaskSnapshot::read(&gone).is_err());
    }

    #[test]
    fn leaves_out_a_file_that_is_gone() {
        let folder = tempfile::tempdir().unwrap();

        assert_eq!(content_of(&folder.path().join("gone")), None);
    }

    #[test]
    fn reports_a_folder_that_cannot_be_listed() {
        let folder = tempfile::tempdir().unwrap();
        let locked = folder.path().join("review");
        fs::create_dir(&locked).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

        for task in [folder.path(), &folder.path().join("missing")] {
            assert!(matches!(TaskSnapshot::read(task), Err(Error::Io { .. })));
        }
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn takes_a_relative_file_name_and_refuses_a_path() {
        let (_folder, home) = home();
        let task = Path::new("/h/tasks/01-a");
        for name in ["spec.md", "review/round-2/review-code.md", "a..b.md"] {
            assert_eq!(home.task_file(task, name), Some(task.join(name)), "{name}");
            assert!(!home.is_path_argument(name), "{name}");
        }
        let inside = format!("x{}/spec.md", home.root().display());
        for name in [
            "/tmp/x/spec.md",
            "~/spec.md",
            "../02-b/spec.md",
            "./spec.md",
            "a/$HOME",
            "`x`",
            &inside,
        ] {
            assert!(home.is_path_argument(name), "{name}");
            assert_eq!(home.task_file(task, name), None, "{name}");
        }
        for name in ["", "a//b", "a/", "a\\b"] {
            assert_eq!(home.task_file(task, name), None, "{name}");
        }
    }
}
