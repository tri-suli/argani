//! The approval of an intent or a spec by the binary (FR-ART-017). The writer of a document
//! cannot approve it: only this action writes another status than `draft`.

use crate::checker::{
    Artifact, Context, DEFAULT_CRITERIA_LIMIT, Environment, Moment, Source, check,
};
use crate::home::{FoundTask, Timestamp};
use crate::stage::{Column, Stage};

use super::framework::{Actions, Current, Plan, Refusal, Result, Write};

const DRAFT: &str = "Status: draft";

impl Actions<'_> {
    /// Marks the intent or spec that waits for its approval as approved by Argani.
    pub fn approve(&self, task: &FoundTask, environment: &Environment<'_>) -> Result<Stage> {
        self.write_task(task, |current| {
            let column = current.stage.column();
            let refused = || Refusal::NotAllowed {
                task: task.code.clone(),
                column,
            };
            let (name, artifacts): (_, &[Artifact]) = match column {
                Column::Intake => ("intent.md", &[Artifact::Intent]),
                Column::Spec => ("spec.md", &[Artifact::Spec, Artifact::Verification]),
                _ => return Err(refused().into()),
            };
            // Before the stage is looked at, so that a rule that the stage also checks is named.
            let violations = violations(current, artifacts, environment);
            if !violations.is_empty() {
                return Err(Refusal::Violations(violations).into());
            }
            let waiting = matches!(
                current.stage,
                Stage::NeedsIntentApproval | Stage::NeedsSpecApproval
            );
            let draft = current
                .snapshot
                .files
                .get(name)
                .and_then(|content| std::str::from_utf8(content.as_deref()?).ok())
                .filter(|_| waiting)
                .ok_or_else(refused)?;
            let approved = format!(
                "Status: approved by argani on {}",
                Timestamp::from(self.now).date()
            );
            Ok(Plan {
                writes: vec![Write::File {
                    name: name.to_owned(),
                    content: draft.replacen(DRAFT, &approved, 1).into_bytes(),
                }],
                ..Plan::default()
            })
        })
    }
}

/// What the documents of one gate break when an action is about to accept them.
fn violations(
    current: &Current,
    artifacts: &[Artifact],
    environment: &Environment<'_>,
) -> Vec<crate::checker::Violation> {
    let files = &current.snapshot.files;
    let bytes = |name: &str| files.get(name).and_then(|content| content.as_deref());
    let text = |name| {
        bytes(name)
            .and_then(|content| std::str::from_utf8(content).ok())
            .unwrap_or_default()
    };
    let names: Vec<&str> = files.keys().map(String::as_str).collect();
    let project = current.project.as_ref();
    let human_reasons = project.map(|project| project.human_reasons());
    let context = Context {
        intent: text("intent.md"),
        spec: text("spec.md"),
        verification: text("verification.md"),
        spec_before: None,
        verification_before: None,
        task_files: &names,
        criteria_limit: project
            .and_then(|project| project.criteria_limit())
            .unwrap_or(DEFAULT_CRITERIA_LIMIT),
        human_reasons: human_reasons.as_deref().unwrap_or_default(),
        evidence: &[],
        answers: &[],
    };
    artifacts
        .iter()
        .flat_map(|artifact| {
            let source = bytes(&artifact.path()).map_or(Source::Missing, Source::Bytes);
            check(artifact, source, &context, Moment::Action(environment))
        })
        .collect()
}

#[cfg(test)]
mod tests;
