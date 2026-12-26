//! Which project a directory belongs to (FR-BRD-003).

use std::path::{Component, Path, PathBuf};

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
        if is_within(&real, &home) {
            return Err(not_registered(&real));
        }
        for ancestor in real.ancestors() {
            // A snapshot of such a root would read the Argani home (FR-BRD-002).
            let holds_home = is_within(&home, ancestor);
            // A project of a newer version is not passed over for one further up: the action
            // would reach a task of the wrong project (PRD-05 section 10.2).
            self.refuse_newer_project(&projects, |document| {
                let texts = |key: &str| {
                    let list = document[key].as_array().into_iter().flatten();
                    list.filter_map(Value::as_str)
                };
                let patterns = texts("workingPaths").filter(|_| !holds_home);
                is_root(ancestor, texts("paths").map(Path::new), patterns)
            })?;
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

/// `working_paths` says whether a pattern may make `directory`, a real path, a project root.
fn claims(entry: &ProjectFile, directory: &Path, working_paths: bool) -> bool {
    let Ok(project) = &entry.project else {
        return false;
    };
    let patterns = project
        .setting("workingPaths")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .filter(|_| working_paths);
    is_root(
        directory,
        project.paths.iter().map(PathBuf::as_path),
        patterns,
    )
}

/// Whether `directory`, a real path, is one of `paths` or matches one of `patterns`.
fn is_root<'a>(
    directory: &Path,
    mut paths: impl Iterator<Item = &'a Path>,
    mut patterns: impl Iterator<Item = &'a str>,
) -> bool {
    let wanted = comparable(directory, PATHS_IGNORE_CASE);
    paths.any(|path| {
        comparable(&real_path(path), PATHS_IGNORE_CASE).is_some_and(|path| Some(path) == wanted)
    }) || patterns.any(|pattern| matches_pattern(pattern, directory, PATHS_IGNORE_CASE))
}

/// The path with the symlinks of its existing part resolved; the rest stays as written, and
/// so does a relative path (FR-BRD-003).
// shortcut: a part that the disk holds in another Unicode form counts as missing; search the
// folder for it when such a symlink is reported.
pub(in crate::home) fn real_path(path: &Path) -> PathBuf {
    let (real, rest) = path
        .ancestors()
        .filter(|_| path.is_absolute())
        .find_map(|found| found.canonicalize().ok().zip(path.strip_prefix(found).ok()))
        .unwrap_or((PathBuf::new(), path));
    real.join(rest)
}

/// Whether `inner` is `outer` or lies inside it, as paths are compared. Text that is not UTF-8
/// is read lossily, which can only find more overlap.
pub(in crate::home) fn is_within(inner: &Path, outer: &Path) -> bool {
    let form = |path: &Path| {
        let real = real_path(path);
        PathBuf::from(comparable_text(&real.to_string_lossy(), PATHS_IGNORE_CASE))
    };
    form(inner).starts_with(form(outer))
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

/// `*` and `?` stay within one segment; every other character stands for itself. The part
/// before the first segment with a wildcard is resolved like any path.
// shortcut: a directory that matches only by a symlink after that part is not found, because the
// directory is compared by its real path; resolve the matches on disk when that is reported.
pub(super) fn matches_pattern(pattern: &str, directory: &Path, ignore_case: bool) -> bool {
    let parts = Path::new(pattern).components();
    let wild = |part: &Component| part.as_os_str().to_string_lossy().contains(['*', '?']);
    let literal: PathBuf = parts.clone().take_while(|part| !wild(part)).collect();
    let rest: PathBuf = parts.skip_while(|part| !wild(part)).collect();
    let literal = comparable_text(&real_path(&literal).to_string_lossy(), ignore_case);
    let mut glob = fixed_width(&literal, false);
    if !rest.as_os_str().is_empty() {
        let rest = comparable_text(&rest.to_string_lossy(), ignore_case);
        glob = format!(
            "{}/{}",
            glob.trim_end_matches('/'),
            fixed_width(&rest, true)
        );
    }
    comparable(directory, ignore_case).is_some_and(|path| {
        GlobBuilder::new(&glob)
            .literal_separator(true)
            .build()
            .is_ok_and(|glob| glob.compile_matcher().is_match(fixed_width(&path, false)))
    })
}

/// Every character as `_` and six hexadecimal digits, because `?` of `globset` is one byte and
/// must be one character here. Separators, and wildcards when they count, stay.
fn fixed_width(text: &str, wildcards: bool) -> String {
    text.chars()
        .map(|c| match c {
            '/' => "/".to_owned(),
            '*' if wildcards => "*".to_owned(),
            '?' if wildcards => format!("_{}", "?".repeat(6)),
            _ => format!("_{:06x}", u32::from(c)),
        })
        .collect()
}
