//! Actions whose work may take long (FR-ARC-005): prepared under the task lock, run without any
//! lock but their work marker, and applied only when the task is still as it was.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use argani_messages::key;
use argani_platform::file;
use argani_platform::lock::{Lock, LockError, LockGuard};

use crate::factory::SessionId;
use crate::home::error::at;
use crate::home::{self, Event, FoundTask};
use crate::snapshot::{self, Marker, Status, work_folder_name};
use crate::stage::Stage;

use super::framework::{Actions, Current, Error, Plan, Refusal, Result, Write};

pub(super) const WORK_FOLDERS: &str = "tmp";
/// How often the work folder and the claim are kept fresh (FR-ARC-005).
const HEARTBEAT: Duration = Duration::from_secs(60);
/// How often the work looks whether the task has changed.
const LOOK: Duration = Duration::from_secs(1);
/// How long a finished part waits for the task lock before it is given up.
const PART_LOCK_LIMIT: Duration = Duration::from_secs(60);

/// What the work has run that dropping its result does not undo.
#[derive(Default)]
pub(super) enum Effects {
    #[default]
    None,
    #[cfg_attr(not(test), expect(dead_code, reason = "no action runs a command yet"))]
    /// A command of the project; `criteria` are those that it proves.
    Outside { criteria: Option<Vec<String>> },
}

/// What a long action is, besides its three phases.
#[derive(Default)]
pub(super) struct LongAction<'a> {
    /// The name in the work marker.
    pub(super) name: &'a str,
    /// The factory session that runs it, if one does.
    pub(super) session: Option<&'a SessionId>,
    /// A file that others write while the work runs (the report of another review scope).
    pub(super) ignored: Option<String>,
}

/// What says that the task is as it was: its stage and every file that decides it.
type Fingerprint = (Stage, BTreeMap<String, Option<Vec<u8>>>);

/// The work phase of one long action.
pub(super) struct Running<'a> {
    actions: &'a Actions<'a>,
    task: &'a FoundTask,
    action: &'a LongAction<'a>,
    folder: PathBuf,
    before: Fingerprint,
    beat: SystemTime,
    looked: Option<SystemTime>,
    /// The work was told to stop, so what it has is half done.
    stopped: bool,
    /// The action is refused already and what had to be recorded is recorded.
    refused: bool,
    /// The work sets this when it starts a command; recording its result clears it.
    pub(super) effects: Effects,
}

impl<'a> Running<'a> {
    pub(super) fn folder(&self) -> &Path {
        &self.folder
    }

    /// `true` once the task has changed. The work may ask as often as it likes: the task is
    /// read once a second.
    pub(super) fn should_stop(&mut self) -> bool {
        let now = self.actions.now();
        self.keep_fresh(now);
        let due = self
            .looked
            .is_none_or(|at| now.duration_since(at).map_or(true, |age| age >= LOOK));
        if due && !self.stopped {
            self.looked = Some(now);
            // A read that fails for a moment says nothing about a change.
            self.stopped = self
                .actions
                .current(self.task)
                .is_ok_and(|current| self.fingerprint(&current) != self.before);
        }
        self.stopped
    }

    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "`task run-acceptance`, its caller, is not built yet"
        )
    )]
    /// Records one finished part of the work while the rest goes on. What the task looks like
    /// after it is what the next part is compared with.
    pub(super) fn apply_part(
        &mut self,
        criterion: &str,
        plan: impl FnOnce(&Current) -> Result<Plan>,
    ) -> Result<()> {
        let actions = self.actions;
        let task_lock = self.part_lock(criterion)?;
        let current = actions.current(self.task)?;
        if self.stopped || self.fingerprint(&current) != self.before {
            self.refused = true;
            let (writes, refusal) = self.discard(&current);
            let plan = Plan {
                writes,
                ..Plan::default()
            };
            actions.write_under(self.task, &task_lock, &current, plan)?;
            return Err(refusal.into());
        }
        self.folder_still_there()?;
        let plan = plan(&current)?;
        actions.write_under(self.task, &task_lock, &current, plan)?;
        self.effects = Effects::None;
        self.before = self.fingerprint(&actions.current(self.task)?);
        Ok(())
    }

    fn part_lock(&self, criterion: &str) -> Result<LockGuard<'a>> {
        let lock = self.actions.task_lock_of(self.task);
        let start = self.actions.now();
        loop {
            match self.actions.locks.acquire(&lock, self.actions.holder) {
                Ok(guard) => return Ok(guard),
                Err(LockError::Timeout { .. }) => {}
                Err(error) => return Err(Error::Home(error.into())),
            }
            let waited = self.actions.now().duration_since(start);
            if waited.is_ok_and(|waited| waited >= PART_LOCK_LIMIT) {
                return Err(Refusal::AcceptanceResultUnrecorded {
                    task: self.task.code.clone(),
                    criterion: criterion.to_owned(),
                    seconds: PART_LOCK_LIMIT.as_secs(),
                }
                .into());
            }
        }
    }

    fn keep_fresh(&mut self, now: SystemTime) {
        let due = now
            .duration_since(self.beat)
            .is_ok_and(|age| age >= HEARTBEAT);
        if !due {
            return;
        }
        self.beat = now;
        // Keeps the folder from being taken for one that a killed process left.
        let _ = file::refresh_modified(&self.folder);
        let Some(session) = self.action.session else {
            return;
        };
        // Never waits: the next beat tries again. A claim that was taken over stays as it is.
        let lock = self.actions.task_lock_of(self.task);
        if let Ok(Some(task_lock)) = self.actions.locks.try_acquire(&lock, self.actions.holder) {
            let claim = self.actions.home.task_claim(self.task, &task_lock);
            let _ = claim.renew(now, session.as_str());
        }
    }

    fn fingerprint(&self, current: &Current) -> Fingerprint {
        let mut files = current.snapshot.files.clone();
        files.retain(|name, _| {
            !name.starts_with("notes/")
                && name != "time-limit.md"
                && self.action.ignored.as_ref() != Some(name)
        });
        (current.stage.clone(), files)
    }

    /// What work on a changed task still writes, the record of what it has run, and why it is
    /// refused.
    fn discard(&mut self, current: &Current) -> (Vec<Write>, Refusal) {
        let writes = match std::mem::take(&mut self.effects) {
            Effects::None => Vec::new(),
            Effects::Outside { criteria } => vec![Write::Event(Event::Notice {
                key: key::COMMAND_RESULT_DISCARDED.name().to_owned(),
                criteria,
            })],
        };
        let task = self.task.code.clone();
        let refusal = if current.snapshot.files.contains_key("cancel.md") {
            Refusal::TaskClosed {
                task,
                cancelled: true,
            }
        } else {
            let column = current.stage.column();
            Refusal::NotAllowed { task, column }
        };
        (writes, refusal)
    }

    /// A process that was suspended may find that another action took its folder for a stale
    /// one; its result is then lost.
    fn folder_still_there(&self) -> Result<()> {
        match fs::metadata(&self.folder) {
            Ok(_) => Ok(()),
            Err(source) => Err(at(&self.folder)(source).into()),
        }
    }
}

impl Actions<'_> {
    /// Runs `work` in a folder of its own between `prepare` and `apply`. `work` has to stop when
    /// `Running::should_stop` says so, which happens once the task has changed. The result of
    /// work on a changed task is dropped and the action is refused.
    pub(super) fn long_action<T>(
        &self,
        task: &FoundTask,
        action: &LongAction,
        prepare: impl FnOnce(&Current, &Path) -> Result<()>,
        work: impl FnOnce(&mut Running) -> Result<T>,
        apply: impl FnOnce(&Current, T) -> Result<Plan>,
    ) -> Result<Stage> {
        self.home.ensure()?;
        let task_lock = self.acquire(&self.task_lock_of(task))?;
        if let Some(session) = action.session {
            let claim = self.home.task_claim(task, &task_lock);
            claim.check(self.now(), session)?;
        }
        let current = self.current(task)?;
        let marker = Lock::Work {
            project: task.project.clone(),
            number: task.code.number,
            action: action.name.to_owned(),
        };
        let marker = self
            .locks
            .try_acquire(&marker, self.holder)
            .map_err(home::Error::from)?
            .ok_or_else(|| Refusal::ActionRunning {
                task: task.code.clone(),
            })?;
        let folder = self.work_folder()?;
        // After the marker, so that a second run cannot undo what this one prepares.
        prepare(&current, &folder).inspect_err(|_| {
            let _ = fs::remove_dir_all(&folder);
        })?;
        let mut running = Running {
            actions: self,
            task,
            action,
            folder,
            before: (current.stage.clone(), BTreeMap::new()),
            beat: self.now(),
            looked: None,
            stopped: false,
            refused: false,
            effects: Effects::None,
        };
        running.before = running.fingerprint(&current);
        drop(task_lock);

        let done = work(&mut running);
        let applied = self.apply_work(&mut running, done, apply);
        // Best effort: what stays is removed as stale by a later action.
        let _ = fs::remove_dir_all(&running.folder);
        drop(marker);
        applied
    }

    fn apply_work<T>(
        &self,
        running: &mut Running,
        done: Result<T>,
        apply: impl FnOnce(&Current, T) -> Result<Plan>,
    ) -> Result<Stage> {
        let task = running.task;
        let done = match done {
            // A failure of work on a changed task is reported as the change.
            Err(error)
                if running.refused
                    || !self
                        .current(task)
                        .is_ok_and(|current| running.fingerprint(&current) != running.before) =>
            {
                return Err(error);
            }
            done => done.ok(),
        };
        // What was told to stop is half done, so there is nothing to apply.
        let done = done.filter(|_| !running.stopped);
        self.write_task(task, |current| match done {
            Some(result) if running.fingerprint(current) == running.before => {
                running.folder_still_there()?;
                apply(current, result)
            }
            _ => {
                let (writes, refusal) = running.discard(current);
                Ok(Plan {
                    writes,
                    then_refuse: Some(refusal),
                    ..Plan::default()
                })
            }
        })
    }

    /// A new folder under `tmp/`, after the stale ones are removed. The folders that a snapshot
    /// reservation names stay whatever their age (FR-BRD-021).
    fn work_folder(&self) -> Result<PathBuf> {
        let folders = self.home.root().join(WORK_FOLDERS);
        let projects = fs::read_dir(self.home.root().join("projects"));
        let mut all_known = true;
        for project in projects.into_iter().flatten().flatten() {
            match Marker::read(&project.path()) {
                // It may reserve a folder that this version cannot find in it.
                Err(snapshot::Error::SchemaNewer { .. }) => all_known = false,
                Ok(Some(marker)) if marker.status == Status::Reserved => {
                    if let Some(reserved) = marker.work_dir {
                        let _ = file::refresh_modified(&folders.join(reserved));
                    }
                }
                _ => {}
            }
        }
        if all_known {
            file::remove_stale_directories(&folders, "");
        }
        file::random_number()
            .and_then(|number| {
                let folder = folders.join(work_folder_name(number));
                file::create_directory(&folder).map(|()| folder)
            })
            .map_err(|source: io::Error| at(&folders)(source).into())
    }
}

#[cfg(test)]
mod tests;
