//! Task folders and task codes: listing and finding tasks (FR-BRD-008).

mod create;
#[cfg(test)]
mod tests;

use std::fmt;
use std::fs;
use std::path::{Path, PathBuf};

pub use create::{NewLink, NewTask, PreparedTask, ProjectTasks};

use super::ArganiHome;
use super::config::Project;
use super::error::{Error, RegistryProblem, Result};
use super::registry::folder_names;
use super::slug::title;

pub(super) const REQUEST_FILE: &str = "request.md";

/// `<PREFIX>-<number>`, for example `WEB-12`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskCode {
    pub prefix: String,
    pub number: u64,
}

impl TaskCode {
    /// Reads a code in any letter case.
    pub fn parse(text: &str) -> Option<Self> {
        let (prefix, number) = text.rsplit_once('-')?;
        let letters =
            (2..=6).contains(&prefix.len()) && prefix.bytes().all(|b| b.is_ascii_alphabetic());
        let digits = number.bytes().all(|b| b.is_ascii_digit());
        let number = number.parse().ok().filter(|number| *number > 0)?;
        (letters && digits).then(|| Self {
            prefix: prefix.to_ascii_uppercase(),
            number,
        })
    }
}

impl fmt::Display for TaskCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}-{}", self.prefix, self.number)
    }
}

/// A folder of `tasks/`. `number` is absent when the name is not `<nn>-<slug>`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TaskFolder {
    pub name: String,
    pub path: PathBuf,
    pub number: Option<u64>,
    pub slug: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FoundTask {
    pub project: String,
    pub code: TaskCode,
    pub slug: String,
    pub folder: PathBuf,
    /// Empty when `request.md` cannot be read.
    pub title: String,
}

/// The number and slug of a folder name `<nn>-<slug>`.
fn parts(name: &str) -> Option<(u64, &str)> {
    let (number, slug) = name.split_once('-')?;
    let digits = number.len() >= 2 && number.bytes().all(|b| b.is_ascii_digit());
    let number = number.parse().ok().filter(|number| *number > 0)?;
    let valid = !slug.is_empty()
        && !slug.starts_with('-')
        && slug
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    (digits && valid).then_some((number, slug))
}

/// The number of a task folder name.
pub(crate) fn task_number(name: &str) -> Option<u64> {
    parts(name).map(|(number, _)| number)
}

pub(crate) fn request_title(folder: &Path) -> String {
    fs::read(folder.join(REQUEST_FILE))
        .map(|content| title(&String::from_utf8_lossy(&content)))
        .unwrap_or_default()
}

impl ArganiHome {
    pub fn tasks_folder(&self, project: &str) -> PathBuf {
        self.project_folder(project).join("tasks")
    }

    /// The task folders of a project, sorted by name, without the unfinished ones.
    pub fn task_folders(&self, project: &str) -> Result<Vec<TaskFolder>> {
        let tasks = self.tasks_folder(project);
        Ok(folder_names(&tasks)?
            .into_iter()
            .map(|name| {
                let found = parts(&name);
                TaskFolder {
                    path: tasks.join(&name),
                    number: found.map(|(number, _)| number),
                    slug: found.map(|(_, slug)| slug.to_owned()).unwrap_or_default(),
                    name,
                }
            })
            .collect())
    }

    /// Finds a task by its code on the whole board, or by its slug in `session_project`.
    pub fn find_task(&self, word: &str, session_project: Option<&str>) -> Result<FoundTask> {
        if let Some(code) = TaskCode::parse(word)
            && let Some(project) = self.project_with_prefix(&code.prefix)?
            && let Some(task) = self.only(&project, |folder| folder.number == Some(code.number))?
        {
            return Ok(task);
        }
        if let Some(name) = session_project {
            let project = self.consistent_project(name)?;
            if let Some(task) = self.only(&project, |folder| folder.slug == word)? {
                return Ok(task);
            }
        }
        Err(Error::TaskNotFound {
            task: word.to_owned(),
        })
    }

    /// The one numbered task folder of `project` that `wanted` accepts.
    fn only(
        &self,
        project: &Project,
        wanted: impl Fn(&TaskFolder) -> bool,
    ) -> Result<Option<FoundTask>> {
        let mut found: Vec<(u64, TaskFolder)> = self
            .task_folders(&project.name)?
            .into_iter()
            .filter(|folder| wanted(folder))
            .filter_map(|folder| Some((folder.number?, folder)))
            .collect();
        if found.len() > 1 {
            let names = found.into_iter().map(|(_, folder)| folder.name).collect();
            return Err(self.inconsistent(RegistryProblem::TaskFoldersClash(names)));
        }
        Ok(found.pop().map(|(number, folder)| FoundTask {
            project: project.name.clone(),
            code: TaskCode {
                prefix: project.prefix.clone(),
                number,
            },
            title: request_title(&folder.path),
            slug: folder.slug,
            folder: folder.path,
        }))
    }
}
