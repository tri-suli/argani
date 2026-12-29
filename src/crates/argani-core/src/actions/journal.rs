//! The ledger and the index after the writes of an action (FR-BRD-027), and the warnings that
//! the action leaves for its output.

use std::cell::{Cell, RefCell};
use std::mem;

use argani_platform::clock;
use argani_platform::lock::LockGuard;

use crate::home::{self, Column, Event, FoundTask, History, TaskData};
use crate::index;
use crate::ledger::{self, Continuation, TaskSummary};
use crate::stage::Stage;

use super::aftermath::Discarded;
use super::framework::{Actions, Result};

/// What an action has to tell its caller beside its result.
#[derive(Default)]
pub struct Pending {
    warnings: RefCell<Vec<home::Error>>,
    skipped_lines: Cell<usize>,
    pub(super) discarded: RefCell<Vec<Discarded>>,
    /// An action has written since the last daily cleanup was looked at.
    pub(super) wrote: Cell<bool>,
}

impl Actions<'_> {
    /// The warnings `ledger-unwritable` and `index-unwritable` of what ran since the last call.
    pub fn take_warnings(&self) -> Vec<home::Error> {
        mem::take(&mut self.pending.warnings.borrow_mut())
    }

    /// The damaged ledger lines that the index skipped (`data-line-skipped`).
    pub fn skipped_lines(&self) -> usize {
        self.pending.skipped_lines.get()
    }

    /// Records the summary of the task and brings the index up to date, under the task lock. A
    /// failure does not undo the action, so it is only a warning.
    pub(super) fn record_journal(
        &self,
        task: &FoundTask,
        stage: &Stage,
        task_lock: &LockGuard<'_>,
    ) -> Result<()> {
        let summary = summary(task, stage)?; // coverage: excluded - the history was just read
        let recorded = ledger::record_task_summary(self.home, &summary, task_lock);
        self.warn(recorded);
        if let Some(skipped) = self.warn(index::refresh(self.home, task_lock)) {
            self.pending.skipped_lines.set(skipped);
        }
        Ok(())
    }

    /// Leaves a folder to delete after the output.
    pub(super) fn discard(&self, discarded: Discarded) {
        self.pending.discarded.borrow_mut().push(discarded);
    }

    pub(super) fn warn_of(&self, warning: Option<home::Error>) {
        self.pending.warnings.borrow_mut().extend(warning);
    }

    pub(super) fn warn<T>(&self, result: home::Result<T>) -> Option<T> {
        result
            .map_err(|error| self.pending.warnings.borrow_mut().push(error))
            .ok()
    }
}

fn summary(task: &FoundTask, stage: &Stage) -> Result<TaskSummary> {
    let history = History::read(&task.folder)?.entries; // coverage: excluded - the history was just read
    let done_at = history
        .iter()
        .find(|entry| {
            matches!(
                entry.event,
                Event::Stage {
                    column: Column::Done,
                    ..
                }
            )
        })
        .filter(|_| *stage == Stage::Done)
        .map(|entry| clock::rfc3339(entry.ts.time()));
    let data = TaskData::read(&task.folder, &task.code).ok();
    // A task whose data cannot be read was still first seen when its history began.
    let created_at = data.as_ref().map(|data| data.created_at.clone());
    let created_at = created_at
        .or_else(|| history.first().map(|entry| clock::rfc3339(entry.ts.time())))
        .unwrap_or_default();
    let continues = data
        .and_then(|data| data.continues)
        .map(|link| Continuation {
            code: link.code,
            kind: link.kind,
        });
    Ok(TaskSummary {
        code: task.code.to_string(),
        project: task.project.clone(),
        title: task.title.clone(),
        column: stage.column().name().to_owned(),
        created_at,
        done_at,
        cancelled: *stage == Stage::Cancelled,
        continues,
    })
}

#[cfg(test)]
mod tests;
