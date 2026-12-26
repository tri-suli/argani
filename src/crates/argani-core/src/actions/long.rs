//! Actions whose work may take long (FR-ARC-005): prepared under the task lock, run without any
//! lock but their work marker, and applied only when the task is still as it was.

// Its callers are the long actions, the first of which is not written yet.
#![cfg_attr(not(test), expect(dead_code))]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use argani_messages::key;
use argani_platform::file;
use argani_platform::lock::Lock;

use crate::home::error::at;
use crate::home::{Event, FoundTask};
use crate::snapshot::{Marker, Status};
use crate::stage::Stage;

use super::framework::{Actions, Current, Plan, Refusal, Result, Write};

pub(super) const WORK_FOLDERS: &str = "tmp";

/// Whether the work changes something that dropping its result does not undo.
pub(super) enum Effects {
    None,
    /// A command of the project; `criteria` are those that it proves.
    Outside {
        criteria: Option<Vec<String>>,
    },
}

/// What says that the task is as it was: its stage and every file that decides it.
type Fingerprint = (Stage, BTreeMap<String, Option<Vec<u8>>>);

fn fingerprint(current: &Current) -> Fingerprint {
    let mut files = current.snapshot.files.clone();
    files.retain(|name, _| !name.starts_with("notes/"));
    (current.stage.clone(), files)
}

impl Actions<'_> {
    /// Runs `work` in a folder of its own between `prepare` and `apply`. `work` has to stop when
    /// the function that it gets says so, which happens once the task has changed. The result of
    /// work on a changed task is dropped and the action is refused.
    pub(super) fn long_action<T>(
        &self,
        task: &FoundTask,
        name: &str,
        effects: Effects,
        prepare: impl FnOnce(&Current) -> Result<()>,
        work: impl FnOnce(&Path, &mut dyn FnMut() -> bool) -> Result<T>,
        apply: impl FnOnce(&Current, T) -> Result<Plan>,
    ) -> Result<Stage> {
        self.home.ensure()?;
        let lock = Lock::Task {
            project: task.project.clone(),
            number: task.code.number,
        };
        let task_lock = self.acquire(&lock)?;
        let current = self.current(task)?;
        prepare(&current)?;
        let before = fingerprint(&current);
        let marker = Lock::Work {
            project: task.project.clone(),
            number: task.code.number,
            action: name.to_owned(),
        };
        let marker = self
            .locks
            .try_acquire(&marker, self.holder)
            .map_err(crate::home::Error::from)?
            .ok_or_else(|| Refusal::ActionRunning {
                task: task.code.clone(),
            })?;
        let folder = self.work_folder()?;
        drop(task_lock);

        let mut stopped = false;
        let mut should_stop = || {
            // Keeps the folder from being taken for one that a killed process left.
            let _ = file::refresh_modified(&folder);
            // A read that fails for a moment says nothing about a change.
            stopped |= self
                .current(task)
                .is_ok_and(|current| fingerprint(&current) != before);
            stopped
        };
        let done = work(&folder, &mut should_stop);
        let applied = done.and_then(|result| {
            // What was told to stop is half done, so there is nothing to apply.
            let result = (!stopped).then_some(result);
            self.write_task(task, |current| {
                if let Some(result) = result
                    && fingerprint(current) == before
                {
                    return apply(current, result);
                }
                let writes = match effects {
                    Effects::None => Vec::new(),
                    Effects::Outside { criteria } => vec![Write::Event(Event::Notice {
                        key: key::COMMAND_RESULT_DISCARDED.name().to_owned(),
                        criteria,
                    })],
                };
                let task = task.code.clone();
                let refusal = if current.snapshot.files.contains_key("cancel.md") {
                    Refusal::TaskClosed {
                        task,
                        cancelled: true,
                    }
                } else {
                    let column = current.stage.column();
                    Refusal::NotAllowed { task, column }
                };
                Ok(Plan {
                    writes,
                    then_refuse: Some(refusal),
                    ..Plan::default()
                })
            })
        });
        // Best effort: what stays is removed as stale by a later action.
        let _ = fs::remove_dir_all(&folder);
        drop(marker);
        applied
    }

    /// A new folder under `tmp/`, after the stale ones are removed. The folders that a snapshot
    /// reservation names stay whatever their age (FR-BRD-021).
    fn work_folder(&self) -> Result<PathBuf> {
        let folders = self.home.root().join(WORK_FOLDERS);
        let projects = fs::read_dir(self.home.root().join("projects"));
        for project in projects.into_iter().flatten().flatten() {
            if let Ok(Some(marker)) = Marker::read(&project.path())
                && marker.status == Status::Reserved
                && let Some(reserved) = marker.work_dir
            {
                let _ = file::refresh_modified(&folders.join(reserved));
            }
        }
        file::remove_stale_directories(&folders, "");
        file::random_number()
            .and_then(|number| {
                let folder = folders.join(format!("{number:016x}"));
                file::create_directory(&folder).map(|()| folder)
            })
            .map_err(|source| at(&folders)(source).into())
    }
}

#[cfg(test)]
mod tests;
