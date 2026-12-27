//! Making the snapshot of a project without a diff command (FR-BRD-021): reserved under the
//! task and project locks, built without a lock, and published under both again. The
//! reservation makes its task the only one that is worked on in the project.

use std::cell::RefCell;
use std::path::Path;

use argani_messages::key;
use argani_platform::clock;
use argani_platform::lock::{Lock, LockGuard};
use serde_json::Value;

use crate::factory::{ClaimFile, SessionId};
use crate::home::{Event, FoundTask, History, Project, TaskCode, TaskData, request_title};
use crate::ledger;
use crate::snapshot::{self, Marker, Status};
use crate::stage::{self, Stage};

use super::aftermath::Discarded;
use super::direction::open;
use super::framework::{Actions, Current, Plan, Refusal, Result, Write};
use super::long::{LongAction, WORK_FOLDERS};

/// The role of the agent that changes the files of the project.
const BUILDER: &str = "builder";

/// What `create_snapshot` did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotOutcome {
    /// The snapshot of the task is usable and stays.
    Kept,
    /// `recreated` is the warning `snapshot-recreated`: changes of an earlier Build are not in
    /// the new snapshot.
    Created { recreated: bool },
}

/// What the history and the claim say about Builds.
struct Builds {
    current_started: bool,
    earlier_ran: bool,
    /// `snapshot-recreated` is in the history and no Build has run since.
    warned: bool,
}

impl Actions<'_> {
    pub fn create_snapshot(
        &self,
        task: &FoundTask,
        session: Option<&SessionId>,
    ) -> Result<SnapshotOutcome> {
        loop {
            if let Some(outcome) = self.try_create_snapshot(task, session)? {
                return Ok(outcome);
            }
        }
    }

    /// `None` when `snapshot.json` changed between the check without a lock and the
    /// reservation, so that everything has to be looked at again.
    fn try_create_snapshot(
        &self,
        task: &FoundTask,
        session: Option<&SessionId>,
    ) -> Result<Option<SnapshotOutcome>> {
        self.home.ensure()?;
        let project_folder = self.home.project_folder(&task.project);
        let data = TaskData::read(&task.folder, &task.code)?;
        let root = Path::new(&data.project_root);
        let code = task.code.to_string();
        let seen = entry(&project_folder)?;
        // Checked without a lock: reading every copy may take long.
        let usable = Marker::check_usable(&project_folder, &code, root);
        // A snapshot of a newer version is never replaced (PRD-05 section 10.2).
        if let Err(newer @ snapshot::Error::SchemaNewer { .. }) = usable {
            return Err(newer.into());
        }
        if usable.is_ok() {
            let task_lock = self.acquire(&self.task_lock_of(task))?;
            if let Some(session) = session {
                let claim = self.home.task_claim(task, &task_lock);
                claim.check(self.now(), session)?;
            }
            open(task, &self.current(task)?)?;
            return Ok(Some(SnapshotOutcome::Kept));
        }
        let project = self.home.project(&task.project)?;
        let ignore = texts(&project, "snapshotIgnore");
        let reserved = RefCell::new(None);
        let mut recreated = false;
        let mut changed = false;
        let action = LongAction {
            name: "create-snapshot",
            session,
            ignored: None,
        };
        let done = self.long_action(
            task,
            &action,
            |current, work| {
                let work_dir = work
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned());
                if entry(&project_folder)? != seen {
                    changed = true;
                    // Any refusal ends the run; the caller starts over.
                    let task = task.code.clone();
                    return Err(Refusal::ActionRunning { task }.into());
                }
                let marker = self.reserve(task, current, &project, root, work_dir)?;
                reserved.replace(Some(marker));
                Ok(())
            },
            |running| {
                let folder = running.folder().to_owned();
                let mut should_stop = || running.should_stop();
                Ok(snapshot::create(root, &ignore, &folder, &mut should_stop)?)
            },
            |current, size| {
                let Some(marker) = reserved.borrow().clone() else {
                    return Ok(Plan::default());
                };
                let builds = self.builds(task, current.snapshot.revision())?;
                recreated = builds.earlier_ran;
                // Before the snapshot is published, so that no stop can lose it.
                let notice = (recreated && !builds.warned).then(|| {
                    Write::Event(Event::Notice {
                        key: key::SNAPSHOT_RECREATED.name().to_owned(),
                        criteria: None,
                    })
                });
                let work = self.home.root().join(WORK_FOLDERS);
                let work = work.join(marker.work_dir.as_deref().unwrap_or_default());
                let ready = Marker {
                    status: Status::Ready,
                    work_dir: None,
                    created_at: clock::rfc3339(self.now()),
                    size_bytes: Some(size),
                    ..marker
                };
                let publish = Write::Snapshot {
                    work,
                    ready: Box::new(ready),
                };
                Ok(Plan {
                    writes: notice.into_iter().chain([publish]).collect(),
                    ..Plan::default()
                })
            },
        );
        match done {
            _ if changed => Ok(None),
            Ok(_) => Ok(Some(SnapshotOutcome::Created { recreated })),
            Err(error) => {
                // A failure of the release leaves what a stopped process leaves: a
                // reservation that the next run takes over.
                if let Some(marker) = reserved.into_inner() {
                    let _ = self.release(task, &marker);
                }
                Err(error)
            }
        }
    }

    /// The prepare phase, under the task lock: checks the active task and reserves the project.
    fn reserve(
        &self,
        task: &FoundTask,
        current: &Current,
        project: &Project,
        root: &Path,
        work_dir: Option<String>,
    ) -> Result<Marker> {
        open(task, current)?;
        if project
            .setting("diffCommand")
            .is_some_and(|value| !value.is_null())
        {
            let column = current.stage.column();
            let task = task.code.clone();
            return Err(Refusal::NotAllowed { task, column }.into());
        }
        let project_folder = self.home.project_folder(&task.project);
        let project_lock = self.project_lock(task)?;
        let code = task.code.to_string();
        let found = entry(&project_folder)?;
        if let Some(other) = found.as_ref().filter(|marker| marker.task != code) {
            if let Some((active, title)) = self.active_task(project, &other.task)? {
                return Err(Refusal::NoDiffTaskActive {
                    task: task.code.clone(),
                    active,
                    title,
                }
                .into());
            }
            ledger::ensure_writable(self.home)?;
            snapshot::remove(&project_folder, &project_lock)?;
            self.discard(Discarded::Trash(project_folder.clone()));
        }
        // A damaged `snapshot.json` does not say which task has it, so a Build that runs
        // on another task may still use it.
        let damaged = matches!(
            Marker::read(&project_folder),
            Err(snapshot::Error::Invalid { .. })
        );
        if damaged && let Some((active, title)) = self.running_build(task)? {
            return Err(Refusal::NoDiffTaskActive {
                task: task.code.clone(),
                active,
                title,
            }
            .into());
        }
        let own = found.as_ref().filter(|marker| marker.task == code);
        let revision = current.snapshot.revision();
        // A reservation of this task is what a stopped run left, so no Build can have run.
        if own.is_none_or(|marker| marker.status == Status::Ready)
            && self.builds(task, revision)?.current_started
        {
            let file = snapshot::snapshot_folder(&project_folder);
            return Err(snapshot::Error::Invalid { file }.into());
        }
        let marker = Marker {
            schema_version: snapshot::SCHEMA_VERSION,
            task: code,
            work_tree: root.to_owned(),
            revision,
            status: Status::Reserved,
            work_dir,
            created_at: clock::rfc3339(self.now()),
            size_bytes: None,
            other: own.map(|marker| marker.other.clone()).unwrap_or_default(),
        };
        // Before the first write, as every action does (FR-ARC-004).
        ledger::ensure_writable(self.home)?;
        marker.write(&project_folder)?;
        // The folder of the run that left the old reservation, or of the one that was removed.
        if let Some(old) = found.and_then(|marker| marker.work_dir) {
            self.discard(Discarded::Work(
                self.home.root().join(WORK_FOLDERS).join(old),
            ));
        }
        Ok(marker)
    }

    /// Takes away the reservation of this run, and no other.
    fn release(&self, task: &FoundTask, reservation: &Marker) -> Result<()> {
        let _task_lock = self.acquire(&self.task_lock_of(task))?;
        let project_lock = self.project_lock(task)?;
        let project_folder = self.home.project_folder(&task.project);
        let ours = Marker::read(&project_folder)?.is_some_and(|marker| {
            marker.task == reservation.task && marker.work_dir == reservation.work_dir
        });
        if ours {
            snapshot::remove(&project_folder, &project_lock)?;
            self.discard(Discarded::Trash(project_folder));
        }
        Ok(())
    }

    fn project_lock(&self, task: &FoundTask) -> Result<LockGuard<'_>> {
        let project = task.project.clone();
        self.acquire(&Lock::Project { project })
    }

    /// The code and title of the task that `code` names, while it is neither gone, Done, nor
    /// cancelled.
    fn active_task(&self, project: &Project, code: &str) -> Result<Option<(TaskCode, String)>> {
        let Some(code) = TaskCode::parse(code) else {
            return Ok(None);
        };
        let folders = self.home.task_folders(&project.name)?;
        let Some(folder) = folders
            .into_iter()
            .find(|folder| folder.number == Some(code.number))
        else {
            return Ok(None);
        };
        let snapshot = crate::home::TaskSnapshot::read(&folder.path)?;
        let closed = matches!(
            stage::derive(Some(&snapshot), Some(project)),
            Stage::Done | Stage::Cancelled
        );
        Ok((!closed).then(|| (code, request_title(&folder.path))))
    }

    /// The code and title of another task of the project whose held claim has a Build that
    /// runs. Refuses a claim of a newer version, which counts as held: whether a Build runs
    /// cannot be read from it.
    fn running_build(&self, task: &FoundTask) -> Result<Option<(TaskCode, String)>> {
        for folder in self.home.task_folders(&task.project)? {
            let Some(number) = folder.number.filter(|number| *number != task.code.number) else {
                continue;
            };
            let claim = match self.home.read_claim(&task.project, number)? {
                ClaimFile::Present(claim) => claim,
                ClaimFile::Newer(found) => {
                    let file = self.home.claim_file(&task.project, number);
                    return Err(crate::home::Error::HomeSchemaNewer { file, found }.into());
                }
                ClaimFile::Absent | ClaimFile::Damaged => continue,
            };
            let builds = claim
                .running_agents
                .iter()
                .any(|agent| agent.run.step.role == BUILDER);
            if builds && claim.is_held(self.now()) {
                let prefix = task.code.prefix.clone();
                let title = request_title(&folder.path);
                return Ok(Some((TaskCode { prefix, number }, title)));
            }
        }
        Ok(None)
    }

    fn builds(&self, task: &FoundTask, revision: u32) -> Result<Builds> {
        let history = History::read(&task.folder)?;
        let warned = history
            .entries
            .iter()
            .rev()
            .find_map(|entry| match &entry.event {
                Event::Notice { key: of, .. } if of == key::SNAPSHOT_RECREATED.name() => Some(true),
                Event::Run(record) if record.run.step.role == BUILDER => Some(false),
                _ => None,
            })
            .unwrap_or(false);
        let mut runs: Vec<(String, u32)> = history
            .entries
            .into_iter()
            .filter_map(|entry| match entry.event {
                Event::Run(record) => Some((record.run.step.role, record.run.step.revision)),
                _ => None,
            })
            .collect();
        if let ClaimFile::Present(claim) = self.home.read_claim(&task.project, task.code.number)? {
            let running = claim.running_agents.into_iter();
            runs.extend(running.map(|agent| (agent.run.step.role, agent.run.step.revision)));
        }
        let builder = |wanted: &dyn Fn(u32) -> bool| {
            runs.iter().any(|(role, of)| role == BUILDER && wanted(*of))
        };
        Ok(Builds {
            current_started: builder(&|of| of == revision),
            earlier_ran: builder(&|of| of < revision),
            warned,
        })
    }
}

/// `snapshot.json`; a damaged one names no task and may be replaced.
fn entry(project_folder: &Path) -> Result<Option<Marker>> {
    match Marker::read(project_folder) {
        Err(snapshot::Error::Invalid { .. }) => Ok(None),
        found => Ok(found?),
    }
}

fn texts(project: &Project, key: &str) -> Vec<String> {
    let list = project.setting(key).and_then(Value::as_array);
    let texts = list.into_iter().flatten().filter_map(Value::as_str);
    texts.map(str::to_owned).collect()
}

#[cfg(test)]
mod tests;
