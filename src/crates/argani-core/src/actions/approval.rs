//! The approval of an intent or a spec by the binary (FR-ART-017). The writer of a document
//! cannot approve it: only this action writes another status than `draft`.

use argani_messages::key;

use crate::checker::reading;
use crate::checker::{
    Artifact, Context, DEFAULT_CRITERIA_LIMIT, Environment, Moment, Source, check,
    human_action_list,
};
use crate::factory::SessionId;
use crate::home::{Event, FoundTask, History, Timestamp};
use crate::stage::{Column, Stage};

use super::direction::Target;
use super::framework::{Actions, Current, Plan, Refusal, Result, Write, text};

/// `content` with the status line of its head saying who approved it and when.
pub(super) fn approved(content: &str, by: &str, date: &str) -> String {
    let status = reading::status_line(content);
    (1..)
        .zip(content.split_inclusive('\n'))
        .map(|(number, line)| {
            if Some(number) != status {
                return line.to_owned();
            }
            let ending = &line[line.trim_end_matches(['\r', '\n']).len()..];
            format!("Status: approved by {by} on {date}{ending}")
        })
        .collect()
}

impl Actions<'_> {
    /// Marks the intent or spec that waits for its approval as approved by Argani; refused when
    /// the stage waits for the other document.
    pub fn approve(
        &self,
        task: &FoundTask,
        target: Target,
        session: Option<&SessionId>,
        environment: &Environment<'_>,
    ) -> Result<Stage> {
        self.write_task_of(session, task, |current| {
            let column = current.stage.column();
            let refused = || Refusal::NotAllowed {
                task: task.code.clone(),
                column,
            };
            let gate = match target {
                Target::Intent => Column::Intake,
                Target::Spec => Column::Spec,
            };
            if column != gate {
                return Err(refused().into());
            }
            let name = target.file();
            // shortcut: the `protocol-approval` entry is not written yet, so a declared point
            // (FR-FAC-011) only refuses; open the entry here once it is.
            let declared = current
                .project
                .as_ref()
                .and_then(|project| project.setting("approvalPoints"))
                .and_then(|points| points.as_array())
                .is_some_and(|points| {
                    let point = name.trim_end_matches(".md");
                    points.iter().any(|found| found.as_str() == Some(point))
                });
            if declared {
                return Err(refused().into());
            }
            // Before the stage is looked at, so that a rule that the stage also checks is named.
            check_documents(current, target, environment)?;
            let waiting = matches!(
                current.stage,
                Stage::NeedsIntentApproval | Stage::NeedsSpecApproval
            );
            if !waiting {
                return Err(refused().into());
            }
            let draft = text(current, name);
            let date = Timestamp::from(self.now()).date();
            let mut writes = Vec::new();
            // shortcut: an approval by `APPROVE` gives no notice; add it when the
            // `protocol-approval` entry is written.
            if target == Target::Spec {
                let criteria: Vec<String> = human_action_list(text(current, "verification.md"))
                    .into_iter()
                    .map(|(ac, _)| ac)
                    .collect();
                let notice = Event::Notice {
                    key: key::HUMAN_ACTION_NOTICE.name().to_owned(),
                    criteria: Some(criteria.clone()),
                };
                // Before the spec is written, so that no stop can lose it; a second try adds none.
                // Looked for since the task last had another stage: an approval ends this one.
                let waits = current.stage.name();
                let history = History::read(&task.folder)?;
                let recorded = history
                    .entries
                    .iter()
                    .rev()
                    .take_while(|entry| {
                        !matches!(&entry.event, Event::Stage { stage, .. } if stage != waits)
                    })
                    .any(|entry| entry.event == notice);
                if !criteria.is_empty() && !recorded {
                    writes.push(Write::Event(notice));
                }
            }
            writes.push(Write::File {
                name: name.to_owned(),
                content: approved(draft, "argani", &date).into_bytes(),
            });
            Ok(Plan {
                writes,
                ..Plan::default()
            })
        })
    }
}

/// Refuses when an action is about to accept the documents of `target` and they break a rule.
pub(super) fn check_documents(
    current: &Current,
    target: Target,
    environment: &Environment<'_>,
) -> std::result::Result<(), Refusal> {
    let artifacts: &[Artifact] = match target {
        Target::Intent => &[Artifact::Intent],
        Target::Spec => &[Artifact::Spec, Artifact::Verification],
    };
    let files = &current.snapshot.files;
    let text = |name| text(current, name);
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
    let violations: Vec<_> = artifacts
        .iter()
        .flat_map(|artifact| {
            let content = files.get(&artifact.path()).and_then(Option::as_deref);
            let source = content.map_or(Source::Missing, Source::Bytes);
            check(artifact, source, &context, Moment::Action(environment))
        })
        .collect();
    if violations.is_empty() {
        Ok(())
    } else {
        Err(Refusal::Violations(violations))
    }
}

#[cfg(test)]
mod tests;
