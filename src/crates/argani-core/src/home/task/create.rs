//! Creating a task under the project lock (FR-BRD-007, FR-BRD-010, FR-BRD-025).

use crate::home::unless_newer;
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use argani_platform::clock;
use argani_platform::file;
use argani_platform::lock::{ActionLocks, Holder, Lock, LockGuard};

use super::{FoundTask, REQUEST_FILE, TaskCode, request_title};
use crate::home::ArganiHome;
use crate::home::config::Project;
use crate::home::error::{Error, Result, at, utf8};
use crate::home::history::{Column, Event, History};
use crate::home::slug::slug;
use crate::home::task_data::{
    CheckedOrigin, DetectedBy, Link, LinkKind, SplitReason, TASK_SCHEMA_VERSION, TaskData,
};
use crate::index;
use crate::ledger::{self, Continuation, TaskSummary};
use crate::stage;

const UNFINISHED_PREFIX: &str = ".new-";

/// How a new task relates to older ones.
pub enum NewLink<'a> {
    None,
    /// `--fixes`. `is_done` says whether the origin folder is in stage `done` and not cancelled.
    Fixes {
        origin: &'a TaskCode,
        is_done: &'a dyn Fn(&Path) -> bool,
    },
    /// A part of a split task.
    Split {
        from: &'a TaskCode,
        index: u32,
        reason: SplitReason,
        after: Vec<TaskCode>,
    },
}

pub struct NewTask<'a> {
    /// The description, word for word.
    pub request: &'a str,
    pub working_directory: &'a Path,
    /// The project root that the working directory resolves to.
    pub project_root: &'a Path,
    pub link: NewLink<'a>,
}

/// One project under its lock, for creating tasks.
pub struct ProjectTasks<'run> {
    pub(crate) home: &'run ArganiHome,
    pub(crate) project: Project,
    pub(crate) lock: LockGuard<'run>,
}

/// A task that has its number and files but is not visible yet. A claim is written now.
pub struct PreparedTask<'tasks> {
    pub code: TaskCode,
    /// Damaged ledger lines that were skipped (`data-line-skipped`).
    pub skipped_lines: usize,
    slug: String,
    data: TaskData,
    pub(crate) staging: PathBuf,
    pub(crate) tasks: &'tasks ProjectTasks<'tasks>,
}

impl ArganiHome {
    pub fn lock_tasks<'run>(
        &'run self,
        locks: &'run ActionLocks,
        holder: &Holder,
        project: &str,
    ) -> Result<ProjectTasks<'run>> {
        self.ensure()?;
        // Read first, so that a name that is not a project never becomes a lock file.
        self.project(project)?;
        let lock = Lock::Project {
            project: project.to_owned(),
        };
        let guard = locks.acquire(&lock, holder)?;
        let project = self.consistent_project(project)?;
        if !project.violations.is_empty() {
            return Err(self.invalid_project(&project.name, project.violations));
        }
        Ok(ProjectTasks {
            home: self,
            project,
            lock: guard,
        })
    }

    /// Refuses an origin of a continuation link that is not a `done`, not cancelled task of
    /// `project`; also `task` itself and a task that already links back to it (FR-BRD-010).
    pub fn check_origin(
        &self,
        project: &Project,
        origin: &TaskCode,
        task: Option<&TaskCode>,
        is_done: &dyn Fn(&Path) -> bool,
    ) -> Result<CheckedOrigin> {
        let found = if origin.prefix == project.prefix && task != Some(origin) {
            self.only(project, |folder| folder.number == Some(origin.number))?
        } else {
            None
        };
        let back_link = match (&found, task) {
            (Some(found), Some(task)) => unless_newer(TaskData::read(&found.folder, origin))?
                .and_then(|data| data.continues)
                .is_some_and(|link| link.code == task.to_string()),
            _ => false,
        };
        let usable = found.is_some_and(|found| !back_link && is_done(&found.folder));
        if usable {
            Ok(CheckedOrigin(origin.clone()))
        } else {
            Err(Error::FixesOriginInvalid {
                task: origin.clone(),
            })
        }
    }
}

impl<'run> ProjectTasks<'run> {
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Gives the task its number and writes its files into an unfinished folder.
    pub fn prepare(&self, new: &NewTask) -> Result<PreparedTask<'_>> {
        let (home, project) = (self.home, &self.project);
        if let NewLink::Fixes { origin, is_done } = &new.link {
            home.check_origin(project, origin, None, is_done)?;
        }
        let slug = slug(new.request)?;
        let folders = home.task_folders(&project.name)?;
        let code = |number| TaskCode {
            prefix: project.prefix.clone(),
            number,
        };
        if let Some(number) = folders
            .iter()
            .find(|f| f.slug == slug)
            .and_then(|f| f.number)
        {
            return Err(Error::TaskExists {
                task: code(number),
                slug,
            });
        }
        let now = clock::now();
        let data = task_data(new, now)?;
        let numbers: Vec<_> = folders.iter().filter_map(|folder| folder.number).collect();
        // A claim without a folder is what a stopped creation or a removed task left behind.
        home.remove_orphan_claims(&project.name, &numbers);
        let recorded = ledger::read(home)?;
        ledger::record_missing(home, project, &recorded, &self.lock)?;
        let last = recorded
            .task_numbers()
            .filter(|(prefix, ..)| prefix.eq_ignore_ascii_case(&project.prefix))
            .map(|(.., number)| number)
            .chain(folders.iter().filter_map(|folder| folder.number))
            .max()
            .unwrap_or(0);
        let number = last
            .checked_add(1)
            .ok_or_else(|| at(&home.ledger_file())(io::ErrorKind::InvalidData.into()))?;
        ledger::record_task_number(
            home,
            &data.created_at,
            &project.prefix,
            &project.name,
            number,
        )?;

        let tasks = home.tasks_folder(&project.name);
        file::create_directory(&tasks).map_err(at(&tasks))?;
        file::remove_stale_directories(&tasks, UNFINISHED_PREFIX);
        let staging = file::random_number()
            .and_then(|random| {
                let process = std::process::id();
                let staging = tasks.join(format!("{UNFINISHED_PREFIX}{process}-{random:016x}"));
                file::create_directory(&staging).map(|()| staging)
            })
            .map_err(at(&tasks))?;
        let first = Event::Stage {
            stage: "needs-intake".to_owned(),
            column: Column::Intake,
            reason: None,
        };
        file::write_atomic(&staging.join(REQUEST_FILE), new.request.as_bytes(), true)
            .and_then(|()| History::append_unlocked(&staging, now, first))
            .and_then(|()| data.save(&staging))
            .map_err(at(&staging))
            .map(|()| PreparedTask {
                code: code(number),
                data,
                skipped_lines: recorded.skipped_lines,
                slug,
                staging,
                tasks: self,
            })
    }
}

impl ProjectTasks<'_> {
    /// Records the summary that a task has before its first action, when the ledger has none:
    /// its folder can then be found gone.
    pub(crate) fn summarize(&self, code: &TaskCode, title: &str, data: &TaskData) -> Result<()> {
        let summary = TaskSummary {
            code: code.to_string(),
            project: self.project.name.clone(),
            title: title.to_owned(),
            column: stage::Column::Intake.name().to_owned(),
            created_at: data.created_at.clone(),
            done_at: None,
            cancelled: false,
            continues: data.continues.as_ref().map(|link| Continuation {
                code: link.code.clone(),
                kind: link.kind,
            }),
        };
        ledger::record_created(self.home, &summary, &self.lock)
    }
}

impl PreparedTask<'_> {
    /// Makes the folder visible under its final name and brings the index up to date. The
    /// second value is the warning `index-unwritable`; the task exists all the same.
    pub fn publish(self) -> Result<(FoundTask, Option<Error>)> {
        let project = &self.tasks.project.name;
        let folder = self
            .tasks
            .home
            .tasks_folder(project)
            .join(format!("{:02}-{}", self.code.number, self.slug));
        file::rename_directory(&self.staging, &folder).map_err(at(&folder))?;
        let task = FoundTask {
            project: project.clone(),
            title: request_title(&folder),
            code: self.code,
            slug: self.slug,
            folder,
        };
        let warning = self.tasks.summarize(&task.code, &task.title, &self.data);
        let warning = warning.err();
        let refreshed = index::refresh(self.tasks.home, &self.tasks.lock);
        Ok((task, warning.or(refreshed.err())))
    }
}

fn task_data(new: &NewTask, now: SystemTime) -> Result<TaskData> {
    let working_directory = new
        .working_directory
        .canonicalize()
        .map_err(at(new.working_directory))?;
    let mut data = TaskData {
        schema_version: TASK_SCHEMA_VERSION,
        created_at: clock::rfc3339(now),
        working_directory: utf8(&working_directory)?,
        project_root: utf8(new.project_root)?,
        continues: None,
        continues_edited: false,
        split_from: None,
        split_index: None,
        split_reason: None,
        after: Vec::new(),
        request_language: None,
        unknown: serde_json::Map::new(),
    };
    match &new.link {
        NewLink::None => {}
        NewLink::Fixes { origin, .. } => {
            data.continues = Some(Link {
                code: origin.to_string(),
                kind: LinkKind::Fix,
                detected_by: Some(DetectedBy::Human),
                reason: None,
                unknown: serde_json::Map::new(),
            });
        }
        NewLink::Split {
            from,
            index,
            reason,
            after,
        } => {
            data.split_from = Some(from.to_string());
            data.split_index = Some(*index);
            data.split_reason = Some(*reason);
            data.after = after.iter().map(ToString::to_string).collect();
        }
    }
    Ok(data)
}
