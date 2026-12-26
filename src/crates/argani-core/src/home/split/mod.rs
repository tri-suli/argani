//! The parts of a split task, their links, and their order (FR-BRD-011). The caller holds the
//! task lock of the origin and records the `split` entry in its history first.

#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::Path;

use super::ArganiHome;
use super::error::{Error, Result};
use super::slug::title;
use super::task::{FoundTask, NewLink, NewTask, ProjectTasks, TaskCode, request_title};
use super::task_data::{SplitReason, TaskData};

/// What a part waits for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SplitAfter {
    Origin,
    /// The part with this number.
    Part(u32),
}

/// One part of the report of the `intake` agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SplitPart {
    /// Number of the part, from 2.
    pub index: u32,
    pub description: String,
    pub reason: SplitReason,
    pub after: Vec<SplitAfter>,
}

/// The positions of `parts` so that every part comes after the parts it waits for. A circle is
/// refused; call this before the `split` entry is written.
pub fn split_order(origin: &TaskCode, parts: &[SplitPart]) -> Result<Vec<usize>> {
    let position: HashMap<u32, usize> = parts.iter().map(|part| part.index).zip(0..).collect();
    let waits_for = |part: &SplitPart| -> Vec<usize> {
        let numbers = part.after.iter().filter_map(|after| match after {
            SplitAfter::Part(number) => position.get(number).copied(),
            SplitAfter::Origin => None,
        });
        numbers.collect()
    };
    let mut order = Vec::new();
    let mut placed = vec![false; parts.len()];
    while let Some(next) = (0..parts.len())
        .find(|&i| !placed[i] && waits_for(&parts[i]).iter().all(|&other| placed[other]))
    {
        placed[next] = true;
        order.push(next);
    }
    let Some(mut current) = placed.iter().position(|placed| !placed) else {
        return Ok(order);
    };
    // Every part that is left waits for another one that is left: follow them to the circle.
    let mut walked = Vec::new();
    while !walked.contains(&current) {
        walked.push(current);
        let open = waits_for(&parts[current]).into_iter().find(|&i| !placed[i]);
        current = open.unwrap_or(current);
    }
    let cycle = walked.into_iter().skip_while(|&i| i != current);
    Err(Error::SplitOrderCycle {
        task: origin.clone(),
        cycle: cycle.map(|i| parts[i].index).collect(),
    })
}

/// The tasks of `project` that are parts of `origin`, with their data.
fn existing_parts(
    home: &ArganiHome,
    project: &str,
    origin: &TaskCode,
) -> Result<Vec<(TaskCode, TaskData, String)>> {
    let origin_text = origin.to_string();
    let parts = home
        .task_folders(project)?
        .into_iter()
        .filter_map(|folder| {
            let code = TaskCode {
                prefix: origin.prefix.clone(),
                number: folder.number?,
            };
            // Damaged task data does not stop the split; the part is then not recognised.
            let data = TaskData::read(&folder.path, &code).ok()?;
            (data.split_from.as_deref() == Some(&origin_text))
                .then(|| (code, data, request_title(&folder.path)))
        });
    Ok(parts.collect())
}

impl ArganiHome {
    /// The number of the first part of the next `split` entry of `origin`.
    pub fn next_split_index(&self, project: &str, origin: &TaskCode) -> Result<u32> {
        let parts = existing_parts(self, project, origin)?;
        let largest = parts
            .iter()
            .filter_map(|(_, data, _)| data.split_index)
            .max();
        Ok(largest.map_or(2, |largest| largest.saturating_add(1).max(2)))
    }
}

impl ProjectTasks<'_> {
    /// Creates the parts of `origin` that do not exist yet, in the order of their links, and
    /// returns them. `is_cancelled` says whether a task folder belongs to a cancelled task.
    pub fn create_parts(
        &self,
        origin: &TaskCode,
        parts: &[SplitPart],
        working_directory: &Path,
        project_root: &Path,
        is_cancelled: &dyn Fn(&Path) -> bool,
    ) -> Result<Vec<FoundTask>> {
        let order = split_order(origin, parts)?;
        let name = &self.project().name;
        let existing = existing_parts(self.home, name, origin)?;
        // Which task stands for each part number.
        let mut codes: HashMap<u32, TaskCode> = existing
            .iter()
            .filter_map(|(code, data, _)| Some((data.split_index?, code.clone())))
            .collect();
        let mut created = Vec::new();
        for part in order.into_iter().map(|position| &parts[position]) {
            if codes.contains_key(&part.index) {
                continue;
            }
            let wanted = title(&part.description);
            if let Some((code, ..)) = existing.iter().find(|(.., title)| *title == wanted) {
                codes.insert(part.index, code.clone());
                continue;
            }
            let after = part.after.iter().filter_map(|after| match after {
                SplitAfter::Origin => Some(origin.clone()),
                SplitAfter::Part(number) => codes.get(number).cloned(),
            });
            let new = NewTask {
                request: &part.description,
                working_directory,
                project_root,
                link: NewLink::Split {
                    from: origin,
                    index: part.index,
                    reason: part.reason,
                    after: after.collect(),
                },
            };
            match self.prepare(&new) {
                Ok(prepared) => {
                    let task = prepared.publish()?;
                    codes.insert(part.index, task.code.clone());
                    created.push(task);
                }
                Err(Error::TaskExists { task, slug }) => {
                    let folders = self.home.task_folders(name)?;
                    let cancelled = folders.iter().any(|folder| {
                        folder.number == Some(task.number) && is_cancelled(&folder.path)
                    });
                    if cancelled {
                        return Err(Error::TaskExists { task, slug });
                    }
                    codes.insert(part.index, task);
                }
                Err(error) => return Err(error),
            }
        }
        Ok(created)
    }
}
