//! Read-only view of the tracked files, and the collection of violations.

use std::path::{Path, PathBuf};
use std::process::Command;

pub struct Repository {
    pub root: PathBuf,
    /// Tracked files, relative to the root, with `/` separators.
    pub files: Vec<String>,
}

impl Repository {
    pub fn open(root: &Path) -> Option<Self> {
        let mut repository = Self {
            root: root.to_path_buf(),
            files: Vec::new(),
        };
        repository.files = repository
            .git(&["ls-files", "-z"])?
            .split('\0')
            .filter(|path| !path.is_empty())
            .map(str::to_owned)
            .collect();
        Some(repository)
    }

    /// Output of a git command, or `None` when it fails.
    pub fn git(&self, arguments: &[&str]) -> Option<String> {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(&self.root)
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    pub fn has(&self, path: &str) -> bool {
        self.files.iter().any(|file| file == path)
    }

    /// Content of a tracked file; `None` when it is not tracked, unreadable, or binary.
    pub fn text(&self, path: &str) -> Option<String> {
        if !self.has(path) {
            return None;
        }
        let bytes = std::fs::read(self.root.join(path)).ok()?;
        if bytes.contains(&0) {
            return None;
        }
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// Tracked files below `folder` (written with a trailing `/`), with the extension `extension`.
    pub fn files_in<'a>(
        &'a self,
        folder: &'a str,
        extension: &'a str,
    ) -> impl Iterator<Item = &'a str> {
        self.files
            .iter()
            .map(String::as_str)
            .filter(move |file| file.starts_with(folder) && file.ends_with(extension))
    }
}

/// Folders whose content imitates real projects. The first segment below them is the case folder.
pub const DATA_FOLDERS: [&str; 4] = [
    "src/tests/server/fixtures/",
    "src/tests/web/fixtures/",
    "sample-projects/",
    "plugins/argani/evals/",
];

/// Reports tracked files that the other checks would silently treat as empty.
pub fn unreadable(repository: &Repository, report: &mut Report) {
    for path in &repository.files {
        let file = repository.root.join(path);
        match std::fs::symlink_metadata(&file) {
            Err(_) => report.add(path, format!("structure: '{path}' is tracked but missing from the working tree; restore it or run 'git rm {path}'")),
            Ok(data) if data.is_file() && std::fs::File::open(&file).is_err() => report.add(
                path,
                format!("structure: '{path}' cannot be read; fix its permissions"),
            ),
            Ok(_) => {}
        }
    }
}

#[derive(Default)]
pub struct Report {
    violations: Vec<(String, usize, String)>,
}

impl Report {
    pub fn add(&mut self, path: &str, message: String) {
        self.violations.push((path.to_owned(), 0, message));
    }

    pub fn add_at(&mut self, path: &str, line: usize, message: String) {
        self.violations.push((path.to_owned(), line, message));
    }

    pub fn into_lines(mut self) -> Vec<String> {
        self.violations.sort();
        self.violations.dedup();
        self.violations
            .into_iter()
            .map(|(_, _, message)| message)
            .collect()
    }
}
