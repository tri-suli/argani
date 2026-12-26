//! The copies that a spec check compares with (FR-ART-018, step 3 of the sync action). They have
//! to be there before `spec-writer` runs, or a half finished spec could be approved.

use crate::home::FoundTask;
use crate::stage::Stage;

use super::framework::{Actions, Plan, Result, Write};

impl Actions<'_> {
    /// Keeps `spec.md` and `verification.md` of the round of a spec check, each only when there is
    /// no copy of it yet. Writes nothing at any other stage.
    pub fn keep_spec_copies(&self, task: &FoundTask) -> Result<Stage> {
        self.write_task(task, |current| {
            let Stage::NeedsSpecCheck { round, .. } = current.stage else {
                return Ok(Plan::default());
            };
            let files = &current.snapshot.files;
            let copies = [
                ("spec.md", "spec-before.md"),
                ("verification.md", "verification-before.md"),
            ];
            let writes = copies
                .into_iter()
                .filter_map(|(source, copy)| {
                    let name = format!("review/round-{round}/{copy}");
                    let content = files.get(source).cloned().flatten()?;
                    (!files.contains_key(&name)).then_some(Write::File { name, content })
                })
                .collect();
            Ok(Plan {
                writes,
                ..Plan::default()
            })
        })
    }
}

#[cfg(test)]
mod tests;
