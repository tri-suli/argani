//! Which project a directory belongs to (FR-BRD-003).

use std::path::{Path, PathBuf};

use argani_platform::PATHS_IGNORE_CASE;
use globset::GlobBuilder;
use serde_json::Value;
use unicode_normalization::UnicodeNormalization;

use super::ProjectFile;
use crate::home::ArganiHome;
use crate::home::error::{Error, RegistryProblem, Result};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolution {
    pub project: String,
    /// The registered directory, or the ancestor that a `workingPaths` pattern matches.
    pub root: PathBuf,
}

impl ArganiHome {
    /// The project of `directory`: the closest ancestor that a project claims wins.
    pub fn resolve(&self, directory: &Path) -> Result<Resolution> {
        let projects = self.projects()?;
        let not_registered = |directory: &Path| Error::ProjectNotRegistered {
            directory: directory.to_owned(),
            unreadable: projects
                .iter()
                .filter(|entry| entry.project.is_err())
                .map(|entry| entry.file.clone())
                .collect(),
        };
        let Ok(real) = directory.canonicalize() else {
            return Err(not_registered(directory));
        };
        let home = self.real_root();
        if real.starts_with(&home) {
            return Err(not_registered(&real));
        }
        for ancestor in real.ancestors() {
            // A snapshot of such a root would read the Argani home (FR-BRD-002).
            let holds_home = home.starts_with(ancestor);
            let mut names: Vec<String> = projects
                .iter()
                .filter(|entry| claims(entry, ancestor, !holds_home))
                .map(|entry| entry.folder.clone())
                .collect();
            match names.len() {
                0 => {}
                1 => {
                    return Ok(Resolution {
                        project: names.remove(0),
                        root: ancestor.to_owned(),
                    });
                }
                _ => {
                    return Err(self.inconsistent(RegistryProblem::ProjectsShareDirectory(names)));
                }
            }
        }
        Err(not_registered(&real))
    }
}

/// `working_paths` says whether a pattern may make `directory` a project root.
fn claims(entry: &ProjectFile, directory: &Path, working_paths: bool) -> bool {
    let Ok(project) = &entry.project else {
        return false;
    };
    let Some(registered) = comparable(directory, PATHS_IGNORE_CASE) else {
        return false;
    };
    project
        .paths
        .iter()
        .any(|path| comparable(path, PATHS_IGNORE_CASE).as_ref() == Some(&registered))
        || working_paths
            && project
                .setting("workingPaths")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .any(|pattern| matches_pattern(pattern, directory, PATHS_IGNORE_CASE))
}

/// A path as it is compared; nothing for a path that is not UTF-8, which no registered path
/// or pattern names.
pub(super) fn comparable(path: &Path, ignore_case: bool) -> Option<String> {
    path.to_str().map(|text| comparable_text(text, ignore_case))
}

/// NFC, without trailing separators, lowercase where the platform ignores letter case.
pub(super) fn comparable_text(text: &str, ignore_case: bool) -> String {
    let path: PathBuf = Path::new(text).components().collect();
    let text: String = path.to_string_lossy().nfc().collect();
    if ignore_case {
        text.to_lowercase()
    } else {
        text
    }
}

/// `*` and `?` stay within one segment; every other character stands for itself.
pub(super) fn matches_pattern(pattern: &str, directory: &Path, ignore_case: bool) -> bool {
    let glob: String = comparable_text(pattern, ignore_case)
        .chars()
        .map(|c| match c {
            '*' | '?' => c.to_string(),
            _ => globset::escape(&c.to_string()),
        })
        .collect();
    comparable(directory, ignore_case).is_some_and(|path| {
        GlobBuilder::new(&glob)
            .literal_separator(true)
            .build()
            .is_ok_and(|glob| glob.compile_matcher().is_match(path))
    })
}
