//! The actions that change the direction of a task: cancel, revise, and rework (FR-ART-020 to
//! FR-ART-022).

use crate::checker::{reading, round_file};
use crate::home::{FoundTask, Timestamp};
use crate::ledger;
use crate::snapshot;
use crate::stage::{self, Stage};

use super::framework::{Actions, Current, Plan, Refusal, Result, Write, fenced, text};

/// Where the request of a human came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Via {
    Cli,
    Office,
}

impl Via {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Office => "office",
        }
    }
}

/// The document that `revise` sends back to its writer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Intent,
    Spec,
}

impl Target {
    /// The file of the document.
    pub(super) fn file(self) -> &'static str {
        match self {
            Self::Intent => "intent.md",
            Self::Spec => "spec.md",
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Intent => "intent",
            Self::Spec => "spec",
        }
    }
}

/// What `revise` did: a resumed revision keeps its own target and number.
#[derive(Debug, PartialEq, Eq)]
pub struct Revised {
    pub stage: Stage,
    pub target: Target,
    pub number: u32,
}

/// What `revise` of each target moves besides the gate returns, the document itself first: it is
/// what says which revision a stopped one was.
const FROM_SPEC: [&str; 8] = [
    "spec.md",
    "verification.md",
    "plan.md",
    "build.md",
    "review",
    "decision.md",
    "needs-human.md",
    "handover.md",
];

/// Whether the files say that the task is Done. A task with a broken file has the stage `error`,
/// and that must not reopen it.
fn handed_over(current: &Current) -> bool {
    let files = &current.snapshot.files;
    let last = files
        .keys()
        .filter_map(|name| Some(round_file(name)?.0))
        .max();
    let Some(last) = last.map(|round| format!("Round: {round}")) else {
        return false;
    };
    let lines = |name| text(current, name).lines().map(str::trim_end);
    reading::decision_verdict(text(current, "decision.md")) == Some("APPROVE")
        && lines("decision.md").any(|line| line == last)
        && lines("handover.md").any(|line| line == last)
        && lines("handover.md").any(|line| line.starts_with("Completed: "))
}

/// A finished task, cancelled or not, is not reopened.
pub(super) fn open(task: &FoundTask, current: &Current) -> Result<()> {
    let cancelled = current.snapshot.files.contains_key("cancel.md");
    if cancelled || matches!(current.stage, Stage::Done | Stage::Cancelled) || handed_over(current)
    {
        return Err(Refusal::TaskClosed {
            task: task.code.clone(),
            cancelled: cancelled || current.stage == Stage::Cancelled,
        }
        .into());
    }
    Ok(())
}

/// `wanted`, or the next name like it that holds nothing: what a stopped revision moved is not
/// written over.
fn free_name(current: &Current, wanted: &str) -> String {
    let taken = |name: &str| {
        let inside = format!("{name}/");
        current.snapshot.files.contains_key(name)
            || current.snapshot.folders.contains(name)
            || current
                .snapshot
                .files
                .keys()
                .any(|file| file.starts_with(&inside))
    };
    let (stem, extension) = wanted
        .strip_suffix(".md")
        .map_or((wanted, ""), |stem| (stem, ".md"));
    let mut name = wanted.to_owned();
    let mut number = 1;
    while taken(&name) {
        number += 1;
        name = format!("{stem}-{number}{extension}");
    }
    name
}

/// The note as one line; an empty one is refused.
pub(super) fn one_line(note: &str) -> Result<String> {
    let line = note.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return Err(Refusal::NoteMissing.into());
    }
    Ok(line)
}

/// `cancel.md`.
pub(super) fn cancellation(
    task: &FoundTask,
    timestamp: Timestamp,
    reason: Option<&str>,
    via: Via,
) -> Write {
    let mut content = format!(
        "# Cancelled: {}\n\nCancelled: {}\nVia: {}\n",
        task.title,
        timestamp.to_seconds(),
        via.name()
    );
    if let Some(Ok(reason)) = reason.map(one_line) {
        content += &format!("Reason: {reason}\n");
    }
    Write::File {
        name: "cancel.md".to_owned(),
        content: content.into_bytes(),
    }
}

/// The reason that `cancel.md` of the task gives.
pub fn cancel_reason(task: &FoundTask) -> Option<String> {
    let content = std::fs::read_to_string(task.folder.join("cancel.md")).ok()?;
    let reason = |line: &str| line.strip_prefix("Reason: ").map(str::to_owned);
    content.lines().find_map(reason)
}

/// The review of the human of `round`, its note folded into one finding.
pub(super) fn human_review(round: u32, note: &str) -> Write {
    let note = one_line(note).unwrap_or_default();
    Write::File {
        name: format!("review/round-{round}/review-human.md"),
        content: format!("CHANGES\n\n- [Important] What: {note}\n\n=== END OF REVIEW ===\n")
            .into_bytes(),
    }
}

impl Actions<'_> {
    /// Whether a cancellation stopped after `cancel.md`: the ledger, which is written last, does
    /// not say that the task is cancelled, or the snapshot of the task is still there. What
    /// cannot be read, or is of a newer version, does not say that something is left.
    pub(super) fn cancel_stopped(&self, task: &FoundTask, current: &Current) -> bool {
        if current.stage != Stage::Cancelled {
            return false;
        }
        let code = task.code.to_string();
        let Ok(ledger) = ledger::read(self.home) else {
            return false;
        };
        let summarized = ledger
            .tasks()
            .get(&(task.project.as_str(), code.as_str()))
            .and_then(|state| state.summary)
            .is_some_and(|summary| summary.cancelled);
        let project_folder = self.home.project_folder(&task.project);
        !summarized || matches!(snapshot::owned_by(&project_folder, &code), Ok(Some(_)))
    }

    /// Writes `cancel.md` and takes the snapshot of the task away. Run again after a stop, it
    /// does only what is left, and leaves `cancel.md` as it is.
    pub fn cancel(&self, task: &FoundTask, reason: Option<&str>, via: Via) -> Result<Stage> {
        self.write_task(task, |current| {
            if self.cancel_stopped(task, current) {
                return Ok(Plan {
                    closes_task: true,
                    ..Plan::default()
                });
            }
            open(task, current)?;
            Ok(Plan {
                writes: vec![cancellation(task, Timestamp::from(self.now()), reason, via)],
                closes_task: true,
                ..Plan::default()
            })
        })
    }

    /// Records the note as the finding of a new review round of the human.
    pub fn rework(&self, task: &FoundTask, note: &str) -> Result<Stage> {
        self.write_task(task, |current| {
            let note = one_line(note)?;
            open(task, current)?;
            let rounds = current
                .project
                .as_ref()
                .map(|project| stage::rounds(&current.snapshot, project))
                .unwrap_or_default();
            let checked = current
                .snapshot
                .files
                .contains_key("review/round-1/spec-before.md");
            if !rounds.reviewed && !checked {
                return Err(Refusal::ReworkNoReview {
                    task: task.code.clone(),
                }
                .into());
            }
            // FR-FAC-031: the review is asked for first, then the stage.
            if !matches!(
                current.stage,
                Stage::NeedsSpecCheck { .. }
                    | Stage::NeedsRework { .. }
                    | Stage::NeedsReview { .. }
                    | Stage::NeedsDecision { .. }
                    | Stage::NeedsHandover { .. }
            ) {
                return Err(Refusal::NotAllowed {
                    task: task.code.clone(),
                    column: current.stage.column(),
                }
                .into());
            }
            Ok(Plan {
                writes: vec![human_review(rounds.last + 1, &note)],
                ..Plan::default()
            })
        })
    }

    /// Moves `target` and what was made from it to `revisions/<n>/`. A revision that was stopped
    /// is finished for the target that it had, whatever `target` says.
    pub fn revise(
        &self,
        task: &FoundTask,
        target: Target,
        note: &str,
        via: Via,
    ) -> Result<Revised> {
        let mut done = (target, 0);
        let stage = self.write_task(task, |current| {
            let note = note.trim();
            if note.is_empty() {
                return Err(Refusal::NoteMissing.into());
            }
            open(task, current)?;
            let files = &current.snapshot.files;
            let numbers = files.keys().filter_map(|name| {
                let (number, _) = name.strip_prefix("revisions/")?.split_once('/')?;
                number.parse::<u32>().ok()
            });
            let newest = numbers.max().unwrap_or(0);
            // Read from the files: another problem of the task can hide the stage of a stop.
            let stopped =
                newest > 0 && !files.contains_key(&format!("revisions/{newest}/revise-note.md"));
            let (number, target) = if stopped {
                let had_intent = files.contains_key(&format!("revisions/{newest}/intent.md"));
                let target = if had_intent {
                    Target::Intent
                } else {
                    Target::Spec
                };
                (newest, target)
            } else {
                if !files.contains_key(&format!("{}.md", target.name())) {
                    return Err(Refusal::NotAllowed {
                        task: task.code.clone(),
                        column: current.stage.column(),
                    }
                    .into());
                }
                (newest + 1, target)
            };
            done = (target, number);
            Ok(Plan {
                writes: self.revision(task, current, number, target, note, via),
                ..Plan::default()
            })
        })?;
        let (target, number) = done;
        Ok(Revised {
            stage,
            target,
            number,
        })
    }

    fn revision(
        &self,
        task: &FoundTask,
        current: &Current,
        number: u32,
        target: Target,
        note: &str,
        via: Via,
    ) -> Vec<Write> {
        let folder = format!("revisions/{number}");
        let files = &current.snapshot.files;
        let exists =
            |name: &str| files.contains_key(name) || current.snapshot.folders.contains(name);
        let gates: &[&str] = match target {
            Target::Intent => &["returns/intent-", "returns/spec-"],
            Target::Spec => &["returns/spec-"],
        };
        let returned = files
            .keys()
            .filter(|name| gates.iter().any(|gate| name.starts_with(gate)));
        let moved = (target == Target::Intent)
            .then_some("intent.md")
            .into_iter()
            .chain(FROM_SPEC)
            .filter(|name| exists(name))
            .chain(returned.map(String::as_str));
        let mut writes = vec![Write::Folder(folder.clone())];
        if files.keys().any(|name| name.starts_with("returns/")) {
            writes.push(Write::Folder(format!("{folder}/returns")));
        }
        let mut archived_as = None;
        for name in moved {
            let to = free_name(current, &format!("{folder}/{name}"));
            if name == "needs-human.md" {
                archived_as = Some(to.clone());
            }
            writes.push(Write::Move {
                from: name.to_owned(),
                to,
            });
        }
        // The open entry is the last one of its file. A copy may have moved already.
        let archived = format!("{folder}/needs-human.md");
        let copies = [
            (Some(archived.clone()), files.get(&archived)),
            (archived_as, files.get("needs-human.md")),
        ];
        for (name, content) in copies {
            let entries = content
                .and_then(|content| content.as_deref())
                .and_then(|content| std::str::from_utf8(content).ok());
            if let (Some(name), Some(entries)) = (name, entries)
                && reading::visits(entries)
                    .last()
                    .is_some_and(|visit| !visit.answered)
            {
                let mark = format!("Superseded: revision {number}\n");
                if !entries.ends_with(&mark) {
                    writes.push(Write::File {
                        name,
                        content: format!("{}\n{mark}", entries.trim_end()).into_bytes(),
                    });
                }
            }
        }
        // Written last: it says that the revision is finished.
        writes.push(Write::File {
            name: format!("{folder}/revise-note.md"),
            content: format!(
                "# Revision {number}: {}\n\nTarget: {}\nDate: {}\nVia: {}\n{}",
                task.title,
                target.name(),
                Timestamp::from(self.now()).to_seconds(),
                via.name(),
                fenced(note)
            )
            .into_bytes(),
        });
        writes
    }
}

#[cfg(test)]
mod tests;
