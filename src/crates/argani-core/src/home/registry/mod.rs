//! The projects of the Argani home: reading, registering, and finding the project of a directory
//! (FR-BRD-002 to FR-BRD-004, FR-BRD-025).

mod resolve;
#[cfg(test)]
mod tests;
mod write;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use argani_messages::key;
use serde_json::Value;

use super::ArganiHome;
use super::config::{self, Project, Unreadable};
use super::error::{Error, RegistryProblem, Result, at};
use super::violation::Violation;
pub use resolve::Resolution;
pub(in crate::home) use resolve::is_within;

const PROJECT_FILE: &str = "project.json";

/// One folder of `projects/` that has a `project.json`.
#[derive(Debug)]
pub struct ProjectFile {
    pub folder: String,
    pub file: PathBuf,
    pub project: std::result::Result<Project, Unreadable>,
}

impl ArganiHome {
    pub fn projects_folder(&self) -> PathBuf {
        self.root().join("projects")
    }

    pub fn project_folder(&self, name: &str) -> PathBuf {
        self.projects_folder().join(name)
    }

    pub fn project_file(&self, name: &str) -> PathBuf {
        self.project_folder(name).join(PROJECT_FILE)
    }

    pub fn ledger_file(&self) -> PathBuf {
        self.root().join("ledger.jsonl")
    }

    pub fn board_file(&self) -> PathBuf {
        self.root().join("board.json")
    }

    pub fn index_file(&self) -> PathBuf {
        self.root().join("index.db")
    }

    /// `index_file` without links above it, as SQLite has to open it.
    pub(crate) fn real_index_file(&self) -> PathBuf {
        self.real_root().join("index.db")
    }

    /// The home with symlinks resolved, to compare it with real paths.
    fn real_root(&self) -> PathBuf {
        self.root()
            .canonicalize()
            .unwrap_or_else(|_| self.root().to_owned())
    }

    /// Every project, sorted by folder name. Takes no lock and writes nothing.
    pub fn projects(&self) -> Result<Vec<ProjectFile>> {
        let home = self.real_root();
        let mut projects = Vec::new();
        for folder in folder_names(&self.projects_folder())? {
            let file = self.project_file(&folder);
            let project = match fs::read(&file) {
                Ok(content) => config::parse(&content, &folder, &home, false),
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(_) => Err(Unreadable::Invalid(vec![
                    Violation::new(
                        "(file)",
                        key::PROJECT_CONFIG_INVALID_PROBLEM_UNREADABLE_FILE,
                    )
                    .with("path", file.display()),
                ])),
            };
            projects.push(ProjectFile {
                folder,
                file,
                project,
            });
        }
        Ok(projects)
    }

    /// The project called `name`, when its identity can be read.
    pub fn project(&self, name: &str) -> Result<Project> {
        let found = self
            .projects()?
            .into_iter()
            .find(|entry| entry.folder == name);
        let Some(entry) = found else {
            return Err(Error::ProjectNotRegistered {
                directory: self.project_folder(name),
                unreadable: Vec::new(),
            });
        };
        entry
            .project
            .map_err(|reason| unreadable(entry.folder, entry.file, reason))
    }

    /// The project called `name`, refused when another project has the same prefix.
    pub(super) fn consistent_project(&self, name: &str) -> Result<Project> {
        let project = self.project(name)?;
        self.project_with_prefix(&project.prefix)?;
        Ok(project)
    }

    /// The one project whose prefix is `prefix` in any letter case.
    pub(super) fn project_with_prefix(&self, prefix: &str) -> Result<Option<Project>> {
        let mut found: Vec<Project> = self
            .projects()?
            .into_iter()
            .filter_map(|entry| entry.project.ok())
            .filter(|project| project.prefix.eq_ignore_ascii_case(prefix))
            .collect();
        if found.is_empty() {
            // One whose `prefix` cannot be read may be the one.
            self.refuse_newer_project(&self.projects()?, |document| {
                let other = document["prefix"].as_str();
                other.is_none_or(|other| other.eq_ignore_ascii_case(prefix))
            })?;
        }
        if found.len() > 1 {
            let names = found.into_iter().map(|project| project.name).collect();
            return Err(self.inconsistent(RegistryProblem::ProjectsSharePrefix(names)));
        }
        Ok(found.pop())
    }

    /// Refuses when one of `projects` of a newer version may be the one that is looked for:
    /// `wanted` judges what of its `project.json` can still be read.
    pub(super) fn refuse_newer_project(
        &self,
        projects: &[ProjectFile],
        wanted: impl Fn(&Value) -> bool,
    ) -> Result<()> {
        for entry in projects {
            let Err(Unreadable::Newer { found }) = entry.project else {
                continue;
            };
            let document = fs::read(&entry.file)
                .ok()
                .and_then(|content| serde_json::from_slice(&content).ok());
            if wanted(&document.unwrap_or_default()) {
                let file = entry.file.clone();
                return Err(Error::HomeSchemaNewer { file, found });
            }
        }
        Ok(())
    }

    pub(super) fn inconsistent(&self, problem: RegistryProblem) -> Error {
        Error::RegistryInconsistent {
            home: self.root().to_owned(),
            problem,
        }
    }

    /// The `relatedProjects` of `project` that are not registered: a warning, not a refusal.
    pub fn unregistered_related(&self, project: &Project) -> Result<Vec<String>> {
        let registered = self.projects()?;
        Ok(project
            .setting("relatedProjects")
            .and_then(|value| value.as_array())
            .into_iter()
            .flatten()
            .filter_map(|name| name.as_str())
            .filter(|name| !registered.iter().any(|entry| entry.folder == *name))
            .map(str::to_owned)
            .collect())
    }
}

/// Why `project.json` of `project` cannot be used.
fn unreadable(project: String, file: PathBuf, reason: Unreadable) -> Error {
    match reason {
        Unreadable::Newer { found } => Error::HomeSchemaNewer { file, found },
        Unreadable::Invalid(violations) => Error::ConfigInvalid {
            unreadable: true,
            project,
            file,
            violations,
        },
    }
}

/// Names of the folders in `folder` that do not start with a dot, sorted; none when `folder` is
/// not there. A link that leads nowhere, to itself included, is not there.
pub(super) fn folder_names(folder: &Path) -> Result<Vec<String>> {
    let entries: io::Result<Vec<_>> = fs::read_dir(folder).and_then(Iterator::collect);
    let entries = match entries {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(error) => return Err(at(folder)(error)),
    };
    let mut names: Vec<String> = entries
        .into_iter()
        // One that cannot be examined stays, so that what is in it is reported and not hidden.
        .filter(|entry| {
            fs::metadata(entry.path()).map_or_else(
                |error| match error.kind() {
                    io::ErrorKind::NotFound => false,
                    io::ErrorKind::PermissionDenied => true,
                    // A link that goes in a circle.
                    _ => !entry.file_type().is_ok_and(|kind| kind.is_symlink()),
                },
                |found| found.is_dir(),
            )
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| !name.starts_with('.'))
        .collect();
    names.sort();
    Ok(names)
}
