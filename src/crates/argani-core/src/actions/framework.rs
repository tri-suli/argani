//! The one path of every write of a task folder (FR-ARC-004): the task lock, the stage under that
//! lock, the planned writes in their order, then the stage again in the history. An action only
//! checks its prerequisites and plans; it neither locks nor writes.

use std::io;
use std::path::PathBuf;
use std::time::SystemTime;

use argani_messages::{Key, key};
use argani_platform::file;
use argani_platform::lock::{ActionLocks, Holder, Lock, LockGuard};

use crate::checker::Violation;
use crate::factory::{ClaimFile, SessionId};
use crate::home::error::at;
use crate::home::{
    self, ArganiHome, Column, Event, FoundTask, History, Project, TaskCode, TaskData, TaskSnapshot,
};
use crate::ledger;
use crate::snapshot::{self, Marker, Status};
use crate::stage::{self, Stage, TaskProblem};

use super::aftermath::Discarded;
use super::journal::Pending;
use super::long::WORK_FOLDERS;
use super::waiting::AnswerProblem;

/// What a write action works with. `holder` describes it to who waits for its locks.
pub struct Actions<'run> {
    pub home: &'run ArganiHome,
    pub locks: &'run ActionLocks,
    pub holder: &'run Holder,
    pub clock: &'run dyn Fn() -> SystemTime,
    /// Left for the caller: warnings, and work for after its output.
    pub pending: Pending,
}

/// Why an action is not done. Nothing was written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Refusal {
    TaskClosed {
        task: TaskCode,
        cancelled: bool,
    },
    NotAllowed {
        task: TaskCode,
        column: stage::Column,
    },
    ReworkNoReview {
        task: TaskCode,
    },
    NoteMissing,
    /// The task has the stage `error`; repair it first.
    Unreadable {
        task: TaskCode,
        problem: TaskProblem,
    },
    TimeLimitReasonMissing {
        task: TaskCode,
    },
    /// The task stayed locked, so the result of a command that ran is not recorded.
    AcceptanceResultUnrecorded {
        task: TaskCode,
        criterion: String,
        seconds: u64,
    },
    /// Another task is worked on in this project without a diff command.
    NoDiffTaskActive {
        task: TaskCode,
        active: TaskCode,
        title: String,
    },
    /// The same action of the task holds its work marker.
    ActionRunning {
        task: TaskCode,
    },
    /// No open entry, or not the one that the answer is for.
    NotWaiting {
        task: TaskCode,
        column: stage::Column,
    },
    /// `question` counts from 1; for a human action it is the number of the criterion.
    AnswerInvalid {
        question: u32,
        problem: AnswerProblem,
    },
    /// The document to approve breaks these rules.
    Violations(Vec<Violation>),
}

impl Refusal {
    pub fn key(&self) -> Key {
        match self {
            Self::TaskClosed { .. } => key::TASK_CLOSED,
            Self::NotAllowed { .. } => key::ACTION_NOT_ALLOWED,
            Self::ReworkNoReview { .. } => key::REWORK_NO_REVIEW,
            Self::NoteMissing => key::USAGE,
            Self::TimeLimitReasonMissing { .. } => key::TIME_LIMIT_REASON_MISSING,
            Self::Unreadable { .. } => key::TASK_UNREADABLE,
            Self::AcceptanceResultUnrecorded { .. } => key::ACCEPTANCE_RESULT_UNRECORDED,
            Self::NoDiffTaskActive { .. } => key::NO_DIFF_TASK_ACTIVE,
            Self::ActionRunning { .. } => key::ACTION_RUNNING,
            Self::NotWaiting { .. } => key::TASK_NOT_WAITING,
            Self::AnswerInvalid { .. } => key::ANSWER_INVALID,
            // Each violation has its own entry; this one says that there are some.
            Self::Violations(_) => key::ARTIFACT_INVALID,
        }
    }
}

#[derive(Debug)]
pub enum Error {
    Refused(Refusal),
    Home(home::Error),
    Snapshot(snapshot::Error),
}

impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

impl From<home::Error> for Error {
    fn from(error: home::Error) -> Self {
        Self::Home(error)
    }
}

impl From<snapshot::Error> for Error {
    fn from(error: snapshot::Error) -> Self {
        Self::Snapshot(error)
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// The task as an action finds it under the task lock.
pub(super) struct Current {
    pub(super) snapshot: TaskSnapshot,
    /// `None` when the configuration cannot be read.
    pub(super) project: Option<Project>,
    pub(super) stage: Stage,
}

/// One write inside the task folder; names are relative to it.
pub(super) enum Write {
    /// Replaces the file as a whole.
    File { name: String, content: Vec<u8> },
    /// Creates the folder and its missing parents.
    Folder(String),
    /// Moves a file or a folder.
    Move { from: String, to: String },
    /// Adds an entry to the history.
    Event(Event),
    /// Replaces `task.json`.
    TaskData(Box<TaskData>),
    /// Moves a finished snapshot into place, under the project lock (FR-BRD-021). It is not in
    /// the task folder, but it keeps its place in the order of the writes.
    Snapshot { work: PathBuf, ready: Box<Marker> },
}

/// The writes of an action in the order that survives a stop between any two of them.
#[derive(Default)]
pub(super) struct Plan {
    pub(super) writes: Vec<Write>,
    /// The action ends the task, so its snapshot goes too (FR-BRD-021).
    pub(super) closes_task: bool,
    /// The refusal that the action ends with after its writes.
    pub(super) then_refuse: Option<Refusal>,
}

/// Refuses an action that needs the task to have a stage.
pub(super) fn readable(task: &FoundTask, current: &Current) -> Result<()> {
    if let Stage::Error(problem) = &current.stage {
        return Err(Refusal::Unreadable {
            task: task.code.clone(),
            problem: problem.clone(),
        }
        .into());
    }
    Ok(())
}

/// The content of a file of the task, empty when it is missing or not text.
pub(super) fn text<'a>(current: &'a Current, name: &str) -> &'a str {
    let content = current.snapshot.files.get(name).and_then(Option::as_deref);
    std::str::from_utf8(content.unwrap_or_default()).unwrap_or_default()
}

/// `content` as a `~~~text` block, with a fence that no line of it can close.
pub(super) fn fenced(content: &str) -> String {
    let longest = content
        .lines()
        .map(|line| line.trim_start().chars().take_while(|c| *c == '~').count())
        .max()
        .unwrap_or_default();
    let fence = "~".repeat((longest + 1).max(3));
    format!("{fence}text\n{content}\n{fence}\n")
}

impl Actions<'_> {
    /// Runs one action and returns the stage that the task has after it.
    pub(super) fn write_task(
        &self,
        task: &FoundTask,
        plan: impl FnOnce(&Current) -> Result<Plan>,
    ) -> Result<Stage> {
        self.write_task_of(None, task, plan)
    }

    /// `write_task` for an action of a factory step: `session` must be allowed to write.
    pub(super) fn write_task_of(
        &self,
        session: Option<&SessionId>,
        task: &FoundTask,
        plan: impl FnOnce(&Current) -> Result<Plan>,
    ) -> Result<Stage> {
        // Creates what is missing and refuses a home that must not be written.
        self.home.ensure()?;
        let task_lock = self.acquire(&self.task_lock_of(task))?;
        if let Some(session) = session {
            let claim = self.home.task_claim(task, &task_lock);
            claim.check(self.now(), session)?;
        }
        let current = self.current(task)?;
        let plan = plan(&current)?;
        let (stage, refusal) = self.write_under(task, &task_lock, &current, plan)?;
        drop(task_lock);
        match refusal {
            Some(refusal) => Err(refusal.into()),
            None => Ok(stage),
        }
    }

    /// The writes of a plan and what follows them, under the task lock that the caller holds.
    /// Returns the stage after them and the refusal that the plan ends with.
    pub(super) fn write_under(
        &self,
        task: &FoundTask,
        task_lock: &LockGuard<'_>,
        current: &Current,
        plan: Plan,
    ) -> Result<(Stage, Option<Refusal>)> {
        // Before the first write, so that a timeout leaves nothing half done.
        let project_lock = if plan.closes_task {
            let project = task.project.clone();
            Some(self.acquire(&Lock::Project { project })?)
        } else {
            None
        };
        ledger::ensure_writable(self.home)?;
        let project_folder = self.home.project_folder(&task.project);
        let snapshot = match &project_lock {
            Some(_) => snapshot::owned_by(&project_folder, &task.code.to_string())?,
            None => None,
        };
        self.pending.wrote.set(true);
        // Also what a stopped process left set aside.
        let trash = Discarded::Trash(project_folder.clone());
        self.pending.discarded.borrow_mut().push(trash);
        for write in plan.writes {
            self.apply(task, task_lock, write)?;
        }
        if let (Some(project_lock), Some(marker)) = (&project_lock, snapshot) {
            snapshot::remove(&project_folder, project_lock)?;
            let work = marker
                .work_dir
                .filter(|_| marker.status == Status::Reserved);
            self.pending.discarded.borrow_mut().extend(
                work.map(|work| Discarded::Work(self.home.root().join(WORK_FOLDERS).join(work))),
            );
        }
        let stage = self.record_stage(task, task_lock)?;
        // A folder that is gone is looked for only under the project lock.
        if let (Some(project_lock), Some(project)) = (&project_lock, &current.project) {
            let recorded = ledger::read(self.home)?; // coverage: excluded - it was read before the first write
            self.warn(ledger::record_missing(
                self.home,
                project,
                &recorded,
                project_lock,
            ));
        }
        self.record_journal(task, &stage, task_lock)?; // coverage: excluded - the history was just read
        drop(project_lock);
        Ok((stage, plan.then_refuse))
    }

    pub(super) fn now(&self) -> SystemTime {
        (self.clock)()
    }

    pub(super) fn task_lock_of(&self, task: &FoundTask) -> Lock {
        Lock::Task {
            project: task.project.clone(),
            number: task.code.number,
        }
    }

    pub(super) fn acquire(&self, lock: &Lock) -> Result<LockGuard<'_>> {
        self.locks
            .acquire(lock, self.holder)
            .map_err(|error| Error::Home(error.into()))
    }

    pub(super) fn current(&self, task: &FoundTask) -> Result<Current> {
        let snapshot = TaskSnapshot::read(&task.folder)?;
        self.refuse_newer_claim(task)?;
        // A file of a newer schema stops every action on the task (PRD-05 section 10.2). One
        // that is missing or damaged is for the action to judge.
        if let Err(newer @ home::Error::HomeSchemaNewer { .. }) =
            TaskData::read(&task.folder, &task.code)
        {
            return Err(newer.into());
        }
        let project = match self.home.project(&task.project) {
            Err(newer @ home::Error::HomeSchemaNewer { .. }) => return Err(newer.into()),
            project => project.ok(),
        };
        let stage = stage::derive(Some(&snapshot), project.as_ref());
        Ok(Current {
            snapshot,
            project,
            stage,
        })
    }

    fn refuse_newer_claim(&self, task: &FoundTask) -> Result<()> {
        let (project, number) = (&task.project, task.code.number);
        if let ClaimFile::Newer(found) = self.home.read_claim(project, number)? {
            let file = self.home.claim_file(project, number);
            return Err(home::Error::HomeSchemaNewer { file, found }.into());
        }
        Ok(())
    }

    /// The path of `name` in the task folder, refused when it would leave it through a link.
    fn path(&self, task: &FoundTask, name: &str) -> Result<PathBuf> {
        self.home.task_file(&task.folder, name).ok_or_else(|| {
            let path = task.folder.join(name);
            Error::Home(at(&path)(io::ErrorKind::InvalidInput.into()))
        })
    }

    fn apply(&self, task: &FoundTask, task_lock: &LockGuard<'_>, write: Write) -> Result<()> {
        match write {
            Write::Event(event) => History::append(&task.folder, task_lock, self.now(), event)?,
            Write::TaskData(data) => data.write(&task.folder, task_lock)?, // coverage: excluded - needs a disk that fails between writes
            Write::Snapshot { work, ready } => {
                let project = task.project.clone();
                let project_lock = self.acquire(&Lock::Project { project })?; // coverage: excluded - the lock was free a moment before
                let project_folder = self.home.project_folder(&task.project);
                snapshot::publish(&work, &project_folder, &ready, &project_lock)?; // coverage: excluded - needs a disk that fails between writes
                self.discard(Discarded::Trash(project_folder));
            }
            Write::File { name, content } => {
                let path = self.path(task, &name)?;
                path.parent()
                    .map_or(Ok(()), file::create_directory)
                    .and_then(|()| file::write_atomic(&path, &content, true))
                    .map_err(at(&path))?;
            }
            Write::Folder(name) => {
                let path = self.path(task, &name)?;
                file::create_directory(&path).map_err(at(&path))?;
            }
            Write::Move { from, to } => {
                let (from, to) = (self.path(task, &from)?, self.path(task, &to)?);
                file::rename_directory(&from, &to)
                    .and_then(|()| from.parent().map_or(Ok(()), file::sync_directory))
                    .map_err(at(&from))?;
            }
        }
        Ok(())
    }

    fn record_stage(&self, task: &FoundTask, task_lock: &LockGuard<'_>) -> Result<Stage> {
        let stage = self.current(task)?.stage;
        let column = match stage.column() {
            stage::Column::Intake => Column::Intake,
            stage::Column::Spec => Column::Spec,
            stage::Column::Build => Column::Build,
            stage::Column::Review => Column::Review,
            stage::Column::Approve => Column::Approve,
            stage::Column::NeedsHuman => Column::NeedsHuman,
            stage::Column::Done => Column::Done,
        };
        History::record_stage(
            &task.folder,
            task_lock,
            self.now(),
            stage.name(),
            column,
            stage.reason(),
        )?;
        Ok(stage)
    }
}

#[cfg(test)]
mod tests;
