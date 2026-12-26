//! A new entry of `needs-human.md` for a condition that has none yet (PRD-03 10.4.8).

use argani_messages::{Body, Context, Key, Language, entry, fill, key};

use crate::checker::{Gate, reading};
use crate::home::{FoundTask, Timestamp};
use crate::stage::Condition;

use super::framework::{Actions, Current, text};

/// The question and context that the catalog has for an entry that the binary composes.
fn asked(language: Language, key: Key, values: &[(&str, &str)]) -> String {
    let Some(Body::NeedsHuman {
        question,
        context: Context::Single(context),
    }) = entry(language, key).map(|entry| &entry.body)
    else {
        return String::new();
    };
    // Every placeholder of these entries gets its value below.
    format!(
        "Question: {}\nContext: {}\n",
        fill(question, values).unwrap_or_default(),
        fill(context, values).unwrap_or_default()
    )
}

/// What follows `Source:`.
fn body(condition: &Condition, task: &FoundTask, current: &Current) -> String {
    let language = current
        .project
        .as_ref()
        .and_then(|project| project.setting("language"))
        .and_then(|language| language.as_str())
        .filter(|language| *language == "id")
        .map_or(Language::En, |_| Language::Id);
    let round = condition.round().unwrap_or_default();
    match condition {
        Condition::Questions { questions, .. } => format!("{}\n", questions.join("\n")),
        Condition::RoundProblems { drift, .. } => {
            let key = if *drift {
                key::NEEDS_HUMAN_CHANGE_OUTSIDE_TASK
            } else {
                key::NEEDS_HUMAN_REVIEW_ROUNDS_USED_UP
            };
            asked(language, key, &[("round", &round.to_string())])
        }
        Condition::RepeatedDrift { .. } => asked(
            language,
            key::NEEDS_HUMAN_REPEATED_CHANGE_OUTSIDE_TASK,
            &[
                ("round", &round.to_string()),
                ("previous", &round.saturating_sub(1).to_string()),
            ],
        ),
        Condition::HumanAction { criteria, .. } => {
            let steps = reading::human_steps(text(current, "verification.md"), criteria);
            let mut reasons: Vec<&str> = steps.iter().map(|step| step.reason.as_str()).collect();
            reasons.sort_unstable();
            reasons.dedup();
            let mut body = asked(
                language,
                key::NEEDS_HUMAN_HUMAN_ACTION_NEEDED,
                &[
                    ("round", &round.to_string()),
                    ("reasons", &reasons.join(", ")),
                ],
            );
            for step in &steps {
                body += &format!(
                    "AC-{}: {}\nSteps: {}\nObservable: {}\nFails when: {}\n",
                    step.number, step.claim, step.steps, step.observable, step.fails_when
                );
            }
            body
        }
        Condition::ReturnsUsedUp { gate, number } => {
            let (document, upstream, downstream) = match gate {
                Gate::Intent => ("intent.md", "intake", "spec-writer"),
                Gate::Spec => ("spec.md", "spec-writer", "builder"),
            };
            let mut body = asked(
                language,
                key::NEEDS_HUMAN_RETURNS_USED_UP,
                &[
                    ("document", document),
                    ("upstream", upstream),
                    ("downstream", downstream),
                    ("number", &number.to_string()),
                    ("ordinal", &ordinal(*number)),
                    ("task", &task.code.to_string()),
                ],
            );
            for problem in reading::problems(text(current, &condition.source())) {
                body += &format!("Problem: {problem}\n");
            }
            body
        }
    }
}

/// The English ordinal of `number`.
fn ordinal(number: u32) -> String {
    let suffix = match (number % 10, number % 100) {
        (1, rest) if rest != 11 => "st",
        (2, rest) if rest != 12 => "nd",
        (3, rest) if rest != 13 => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

impl Actions<'_> {
    /// `needs-human.md` with one more open entry, for `condition`.
    pub(super) fn with_entry(
        &self,
        task: &FoundTask,
        current: &Current,
        condition: &Condition,
    ) -> String {
        let old = text(current, "needs-human.md").trim_end();
        let number = reading::visits(old)
            .last()
            .map_or(1, |visit| visit.number + 1);
        let head = if old.is_empty() {
            format!("# Needs human: {}", task.title)
        } else {
            old.to_owned()
        };
        let round = condition
            .round()
            .map_or_else(String::new, |round| format!("Round: {round}\n"));
        format!(
            "{head}\n\n## Visit {number}\nReason: {}\nStage: {}\n{round}Asked: {}\nSource: {}\n{}",
            condition.reason(),
            condition.pending_stage(),
            Timestamp::from(self.now()).to_seconds(),
            condition.source(),
            body(condition, task, current)
        )
    }
}
