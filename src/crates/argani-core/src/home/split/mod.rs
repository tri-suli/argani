//! The parts of a split task, their links, and their order (FR-BRD-011). The caller holds the
//! task lock of the origin and records the `split` entry in its history first.

#[cfg(test)]
mod tests;

use crate::home::unless_newer;
use std::collections::HashMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::ArganiHome;
use super::error::{Error, Result};
use super::slug::{slug, title};
use super::task::{FoundTask, NewLink, NewTask, ProjectTasks, TaskCode, TaskFolder, request_title};
use super::task_data::{SplitReason, TaskData};

/// What a part waits for.
/// In the history: the part number, or `"origin"`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "AfterText", into = "AfterText")]
pub enum SplitAfter {
    Origin,
    /// The part with this number.
    Part(u32),
}

const ORIGIN: &str = "origin";

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum AfterText {
    Part(u32),
    Origin(String),
}

impl TryFrom<AfterText> for SplitAfter {
    type Error = &'static str;

    fn try_from(text: AfterText) -> std::result::Result<Self, Self::Error> {
        match text {
            AfterText::Part(index) => Ok(Self::Part(index)),
            AfterText::Origin(word) if word == ORIGIN => Ok(Self::Origin),
            AfterText::Origin(_) => Err("neither a part number nor origin"),
        }
    }
}

impl From<SplitAfter> for AfterText {
    fn from(after: SplitAfter) -> Self {
        match after {
            SplitAfter::Part(index) => Self::Part(index),
            SplitAfter::Origin => Self::Origin(ORIGIN.to_owned()),
        }
    }
}

/// One part of the report of the `intake` agent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitPart {
    /// Number of the part, from 2.
    pub index: u32,
    pub description: String,
    pub reason: SplitReason,
    pub after: Vec<SplitAfter>,
}

/// The positions of `parts` so that every part comes after the parts it waits for. A circle and two
/// parts with the same slug are refused; call this before the `split` entry is written.
pub fn split_order(origin: &TaskCode, parts: &[SplitPart]) -> Result<Vec<usize>> {
    let position: HashMap<u32, usize> = parts.iter().map(|part| part.index).zip(0..).collect();
    for (at, part) in parts.iter().enumerate() {
        let twice = (position.get(&part.index) != Some(&at)).then_some(part.index);
        let unknown = part.after.iter().find_map(|after| match after {
            SplitAfter::Part(number) if !position.contains_key(number) => Some(*number),
            _ => None,
        });
        if let Some(index) = twice.or(unknown) {
            return Err(Error::SplitReportInvalid {
                task: origin.clone(),
                index,
            });
        }
    }
    let mut slugs: HashMap<String, u32> = HashMap::new();
    for part in parts {
        // A description without a slug is refused when its task is prepared.
        let Ok(slug) = slug(&part.description) else {
            continue;
        };
        if let Some(first) = slugs.insert(slug.clone(), part.index) {
            return Err(Error::SplitSlugShared {
                task: origin.clone(),
                slug,
                parts: [first, part.index],
            });
        }
    }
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

/// The tasks among `folders` that are parts of `origin`, with their data and titles.
fn existing_parts(
    folders: &[TaskFolder],
    origin: &TaskCode,
) -> Result<Vec<(TaskCode, TaskData, String)>> {
    let origin_text = origin.to_string();
    let mut parts = Vec::new();
    for folder in folders {
        let Some(number) = folder.number else {
            continue;
        };
        let code = TaskCode {
            prefix: origin.prefix.clone(),
            number,
        };
        // Damaged task data does not stop the split; the part is then not recognised.
        if let Some(data) = unless_newer(TaskData::read(&folder.path, &code))?
            && data.split_from.as_deref() == Some(&origin_text)
        {
            parts.push((code, data, request_title(&folder.path)));
        }
    }
    Ok(parts)
}

/// What `create_parts` created.
#[derive(Debug, Default)]
pub struct SplitTasks {
    pub tasks: Vec<FoundTask>,
    /// Damaged ledger lines that were skipped (`data-line-skipped`).
    pub skipped_lines: usize,
    /// The warning `index-unwritable`, when the index could not follow a part.
    pub index_warning: Option<Error>,
}

impl ArganiHome {
    /// Gives the parts of a report their numbers, before the `split` entry is written: a part
    /// whose description an earlier part of `origin` has keeps that number, the others
    /// continue after the largest one (FR-BRD-011).
    pub fn number_parts(
        &self,
        project: &str,
        origin: &TaskCode,
        parts: &[SplitPart],
    ) -> Result<Vec<SplitPart>> {
        split_order(origin, parts)?;
        // Before the history records them: a part without a slug could never be created.
        for part in parts {
            slug(&part.description)?;
        }
        let existing = existing_parts(&self.task_folders(project)?, origin)?;
        let largest = existing
            .iter()
            .filter_map(|(_, data, _)| data.split_index)
            .max();
        let mut next = largest.map_or(Some(2), |largest| Some(largest.checked_add(1)?.max(2)));
        let numbers = parts
            .iter()
            .map(|part| {
                let wanted = title(&part.description);
                let earlier = existing
                    .iter()
                    .filter(|(.., title)| *title == wanted)
                    .find_map(|(_, data, _)| data.split_index);
                let number = match earlier {
                    Some(number) => number,
                    None => {
                        let number = next.ok_or_else(|| Error::SplitReportInvalid {
                            task: origin.clone(),
                            index: part.index,
                        })?;
                        next = number.checked_add(1);
                        number
                    }
                };
                Ok((part.index, number))
            })
            .collect::<Result<HashMap<u32, u32>>>()?;
        let renumbered = parts.iter().map(|part| SplitPart {
            index: numbers[&part.index],
            after: part
                .after
                .iter()
                .map(|after| match after {
                    SplitAfter::Part(number) => SplitAfter::Part(numbers[number]),
                    SplitAfter::Origin => SplitAfter::Origin,
                })
                .collect(),
            ..part.clone()
        });
        Ok(renumbered.collect())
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
    ) -> Result<SplitTasks> {
        let order = split_order(origin, parts)?;
        let name = &self.project().name;
        // The tasks before this call: only these can be cancelled.
        let folders = self.home.task_folders(name)?;
        let existing = existing_parts(&folders, origin)?;
        // Which task stands for each part number.
        let mut codes: HashMap<u32, TaskCode> = existing
            .iter()
            .filter_map(|(code, data, _)| Some((data.split_index?, code.clone())))
            .collect();
        let mut created = SplitTasks::default();
        // What a stopped run created and did not record.
        for (code, data, title) in &existing {
            let recorded = self.summarize(code, title, data).err();
            created.index_warning = created.index_warning.take().or(recorded);
        }
        for part in order.into_iter().map(|position| &parts[position]) {
            if codes.contains_key(&part.index) {
                continue;
            }
            let wanted = title(&part.description);
            if let Some((code, ..)) = existing.iter().find(|(.., title)| *title == wanted) {
                codes.insert(part.index, code.clone());
                continue;
            }
            // Parts that were passed over can stand for one task.
            let mut after: Vec<TaskCode> = Vec::new();
            for wanted in &part.after {
                let code = match wanted {
                    SplitAfter::Origin => Some(origin),
                    SplitAfter::Part(number) => codes.get(number),
                };
                after.extend(code.filter(|code| !after.contains(code)).cloned());
            }
            let new = NewTask {
                request: &part.description,
                working_directory,
                project_root,
                link: NewLink::Split {
                    from: origin,
                    index: part.index,
                    reason: part.reason,
                    after,
                },
            };
            match self.prepare(&new) {
                Ok(prepared) => {
                    // Every part reads the same ledger.
                    created.skipped_lines = prepared.skipped_lines;
                    let (task, warning) = prepared.publish()?;
                    created.index_warning = created.index_warning.take().or(warning);
                    codes.insert(part.index, task.code.clone());
                    created.tasks.push(task);
                }
                Err(Error::TaskExists { task, slug }) => {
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
