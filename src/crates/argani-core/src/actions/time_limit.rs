//! The change of the time limit of a task, with its record in `time-limit.md` (FR-ART-024).

use crate::checker::{reading, time_limit};
use crate::factory::{SessionId, limit_minutes};
use crate::home::{Event, FoundTask, Timestamp, limit_duration};
use crate::stage::Stage;

use super::direction::open;
use super::framework::{Actions, Plan, Refusal, Result, Write, text};

const TIME_LIMIT: &str = "time-limit.md";

impl Actions<'_> {
    /// Adds one entry to `time-limit.md`; the entries that are there stay as they are. The limit
    /// that the task already has is not a change, so a second try writes nothing.
    pub fn change_time_limit(
        &self,
        task: &FoundTask,
        session: Option<&SessionId>,
        to: &str,
        reason: &str,
    ) -> Result<Stage> {
        self.write_task_of(session, task, |current| {
            open(task, current)?;
            let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
            if reason.is_empty() {
                let task = task.code.clone();
                return Err(Refusal::TimeLimitReasonMissing { task }.into());
            }
            if let Some(violation) = time_limit(to) {
                return Err(Refusal::Violations(vec![violation]).into());
            }
            let minutes = limit_duration(to).unwrap_or(u64::MAX);
            let refused = || Refusal::NotAllowed {
                task: task.code.clone(),
                column: current.stage.column(),
            };
            let old = current.snapshot.files.get(TIME_LIMIT);
            let old = old.and_then(Option::as_deref);
            // There is no limit before the intent is approved.
            let project = current.project.as_ref().ok_or_else(refused)?;
            let from = limit_minutes(
                old.map(|_| text(current, TIME_LIMIT)),
                project,
                reading::approved_risk(text(current, "intent.md")),
            )
            .ok_or_else(refused)?;
            // shortcut: a value above the maximum needs the Needs human entry N-5
            // (FR-ART-016), which is not written yet, so it is only refused.
            if minutes > project.time_limit_maximum() {
                return Err(refused().into());
            }
            if minutes == from {
                return Ok(Plan::default());
            }
            let mut content = old.map_or_else(
                || format!("# Time limit: {}\n", task.title).into_bytes(),
                <[u8]>::to_vec,
            );
            let at = Timestamp::from(self.now).to_seconds();
            content.extend_from_slice(
                format!("\n## {at}\nFrom: {from}m\nTo: {to}\nReason: {reason}\n").as_bytes(),
            );
            Ok(Plan {
                // The file comes last: it is what makes a second try write nothing.
                writes: vec![
                    Write::Event(Event::TimeLimitChanged {
                        from_minutes: from,
                        to_minutes: minutes,
                    }),
                    Write::File {
                        name: TIME_LIMIT.to_owned(),
                        content,
                    },
                ],
                ..Plan::default()
            })
        })
    }
}

#[cfg(test)]
mod tests;
