//! Splitting a task into parts (FR-BRD-011): the report is recorded in the origin first, then
//! one task per part is created, so that a stopped run continues with the same report.

use std::path::Path;

use crate::factory::SessionId;
use crate::home::{Event, FoundTask, History, SplitPart, SplitTasks, TaskData};

use super::direction::open;
use super::framework::{Actions, Plan, Result, Write};

/// What the `intake` agent reports.
#[derive(Clone, Debug, Default)]
pub struct SplitReport {
    /// Empty when the work cannot be split.
    pub parts: Vec<SplitPart>,
    pub cannot_split: Option<String>,
    pub criteria_count: Option<u32>,
}

impl Actions<'_> {
    /// Creates the parts of `task` that do not exist yet. `report` counts only when the history
    /// has no parts for this revision. The skipped lines of the result include those of the
    /// history (`data-line-skipped`).
    pub fn split_task(
        &self,
        task: &FoundTask,
        session: Option<&SessionId>,
        report: &SplitReport,
    ) -> Result<SplitTasks> {
        self.home.ensure()?;
        let task_lock = self.acquire(&self.task_lock_of(task))?;
        if let Some(session) = session {
            let claim = self.home.task_claim(task, &task_lock);
            claim.check(self.now(), session)?;
        }
        let current = self.current(task)?;
        open(task, &current)?;
        let history = History::read(&task.folder)?;
        let revision = current.snapshot.revision();
        let recorded = history
            .entries
            .into_iter()
            .find_map(|entry| match entry.event {
                Event::Split {
                    revision: found,
                    parts,
                    ..
                } if found == revision && !parts.is_empty() => Some(parts),
                _ => None,
            });
        let data = TaskData::read(&task.folder, &task.code)?;
        let (parts, writes) = match recorded {
            Some(parts) => (parts, Vec::new()),
            None => {
                // A circle is refused here, before anything is written.
                let parts = self
                    .home
                    .number_parts(&task.project, &task.code, &report.parts)?;
                let entry = Event::Split {
                    revision,
                    parts: parts.clone(),
                    cannot_split: report.cannot_split.clone(),
                    criteria_count: report.criteria_count,
                };
                (parts, vec![Write::Event(entry)])
            }
        };
        let plan = Plan {
            writes,
            ..Plan::default()
        };
        self.write_under(task, &task_lock, &current, plan)?;
        if parts.is_empty() {
            return Ok(SplitTasks::default());
        }
        let is_cancelled = |folder: &Path| folder.join("cancel.md").exists();
        // The project lock comes after the task lock and goes before it.
        let mut created = self
            .home
            .lock_tasks(self.locks, self.holder, &task.project)?
            .create_parts(
                &task.code,
                &parts,
                Path::new(&data.working_directory),
                Path::new(&data.project_root),
                &is_cancelled,
            )?;
        self.warn_of(created.index_warning.take());
        created.skipped_lines += history.skipped_lines;
        Ok(created)
    }
}

#[cfg(test)]
mod tests;
