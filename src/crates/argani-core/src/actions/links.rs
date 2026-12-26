//! The continuation link of a task (FR-BRD-010). Only the task that has the link is written,
//! never the folder of its origin.

use std::path::Path;

use crate::factory::SessionId;
use crate::home::{
    self, CheckedOrigin, DetectedBy, Event, FoundTask, History, LinkAction, LinkKind, TaskCode,
    TaskData, TaskSnapshot,
};
use crate::stage::{self, Stage};

use super::direction::open;
use super::framework::{Actions, Error, Plan, Result, Write};

/// A correction of the link by a person (`task link`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkChange {
    /// `--to <origin> --type <kind>`
    Add { origin: TaskCode, kind: LinkKind },
    /// `--type <kind>`
    Retype(LinkKind),
    /// `--remove <origin>`
    Remove(TaskCode),
}

/// What became of a link that the `intake` agent reported.
#[derive(Debug)]
pub enum LinkReport {
    Recorded,
    /// The task has a link already, or a person has corrected it.
    Kept,
    /// The warning `task-link-rejected`.
    Rejected(home::Error),
}

impl Actions<'_> {
    /// Changes the link; `false` when it already is as asked. Done and cancelled tasks too.
    pub fn change_link(&self, task: &FoundTask, change: &LinkChange) -> Result<bool> {
        let mut changed = false;
        self.write_task(task, |_| {
            let mut data = TaskData::read(&task.folder, &task.code)?;
            let action = match change {
                LinkChange::Add { origin, kind } => {
                    data.add_link(&self.origin(task, origin)?, *kind)?;
                    Some(LinkAction::Set)
                }
                LinkChange::Retype(kind) => data.change_link(*kind)?.then_some(LinkAction::Changed),
                LinkChange::Remove(origin) => {
                    data.remove_link(origin)?;
                    Some(LinkAction::Removed)
                }
            };
            changed = action.is_some();
            match action {
                Some(action) => link_plan(task, data, action, DetectedBy::Human),
                None => Ok(Plan::default()),
            }
        })?;
        Ok(changed)
    }

    /// Records the link that the `intake` agent recognised, without asking anybody.
    pub fn record_detected_link(
        &self,
        task: &FoundTask,
        session: Option<&SessionId>,
        origin: &TaskCode,
        kind: LinkKind,
        reason: &str,
    ) -> Result<LinkReport> {
        let mut report = LinkReport::Kept;
        self.write_task_of(session, task, |current| {
            open(task, current)?;
            let mut data = TaskData::read(&task.folder, &task.code)?;
            let recorded = self
                .origin(task, origin)
                .and_then(|origin| Ok(data.record_detected_link(&origin, kind, reason)?));
            match recorded {
                Ok(true) => {
                    report = LinkReport::Recorded;
                    return link_plan(task, data, LinkAction::Set, DetectedBy::Intake);
                }
                Ok(false) => {}
                Err(Error::Home(
                    home::Error::FixesOriginInvalid { .. } | home::Error::TaskLinkRejected { .. },
                )) => {
                    let origin = origin.to_string();
                    report = LinkReport::Rejected(home::Error::TaskLinkRejected { origin });
                }
                Err(error) => return Err(error),
            }
            Ok(Plan::default())
        })?;
        Ok(report)
    }

    /// The origin, when `task` may continue it.
    fn origin(&self, task: &FoundTask, origin: &TaskCode) -> Result<CheckedOrigin> {
        let project = self.home.project(&task.project)?;
        let is_done = |folder: &Path| {
            let snapshot = TaskSnapshot::read(folder).ok();
            stage::derive(snapshot.as_ref(), Some(&project)) == Stage::Done
        };
        Ok(self
            .home
            .check_origin(&project, origin, Some(&task.code), &is_done)?)
    }
}

/// The history entry, then `task.json`.
fn link_plan(task: &FoundTask, data: TaskData, action: LinkAction, by: DetectedBy) -> Result<Plan> {
    let event = Event::Link {
        action,
        continues: data.continues.clone(),
        by,
    };
    // A change that a stop left without `task.json` is in the history already.
    let history = History::read(&task.folder)?;
    let last = history
        .entries
        .iter()
        .rev()
        .find(|entry| matches!(entry.event, Event::Link { .. }));
    let event = (last.is_none_or(|last| last.event != event)).then_some(Write::Event(event));
    let data = Write::TaskData(Box::new(data));
    Ok(Plan {
        writes: event.into_iter().chain([data]).collect(),
        ..Plan::default()
    })
}

#[cfg(test)]
mod tests;
