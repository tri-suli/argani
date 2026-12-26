//! The questions of a task in Needs human: of the open entry, of the entry that the sync action
//! will write, or why the task cannot be read (FR-BRD-017).

use std::path::Path;

use argani_messages::{Body, Context, Key, Language, entry, fill, key};

use super::task::text;
use crate::checker::records::{self, Question};
use crate::checker::{Gate, reading};
use crate::home::TaskSnapshot;
use crate::stage::{Condition, Stage, Waiting};

pub(super) struct Place<'a> {
    pub task: &'a str,
    pub folder: &'a Path,
    pub project_file: &'a Path,
    /// Of the board.
    pub language: Language,
    /// Of the files of the task.
    pub written: Language,
}

/// The question of a `needs-human-*` entry, filled.
fn catalog_question(language: Language, key: Key, values: &[(&str, &str)]) -> Question {
    let filled = |text| fill(text, values).unwrap_or_default();
    match entry(language, key).map(|entry| &entry.body) {
        Some(Body::NeedsHuman {
            question,
            context: Context::Single(context),
        }) => Question {
            text: filled(question),
            context: filled(context),
            ..Question::default()
        },
        _ => Question::default(),
    }
}

fn ordinal(language: Language, number: u32) -> String {
    let suffix = match (number % 10, number % 100) {
        _ if language == Language::Id => "",
        (1, hundred) if hundred != 11 => "st",
        (2, hundred) if hundred != 12 => "nd",
        (3, hundred) if hundred != 13 => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

/// What the entry of `condition` will hold.
fn pending(condition: &Condition, snapshot: &TaskSnapshot, place: &Place<'_>) -> Vec<Question> {
    let language = place.written;
    let round = condition.round().unwrap_or(0).to_string();
    let question = match condition {
        Condition::Questions { questions, .. } => {
            return questions
                .iter()
                .map(|block| records::question(block))
                .collect();
        }
        Condition::RoundProblems { drift, .. } => {
            let key = if *drift {
                key::NEEDS_HUMAN_CHANGE_OUTSIDE_TASK
            } else {
                key::NEEDS_HUMAN_REVIEW_ROUNDS_USED_UP
            };
            catalog_question(language, key, &[("round", &round)])
        }
        Condition::RepeatedDrift { round: number } => {
            let previous = number.saturating_sub(1).to_string();
            let values = [("round", round.as_str()), ("previous", &previous)];
            let key = key::NEEDS_HUMAN_REPEATED_CHANGE_OUTSIDE_TASK;
            catalog_question(language, key, &values)
        }
        Condition::HumanAction { criteria, .. } => {
            let verification = text(snapshot, "verification.md");
            let (criteria, reasons) = records::human_criteria(verification, criteria);
            let reasons = reasons.join(", ");
            let values = [("round", round.as_str()), ("reasons", &reasons)];
            let key = key::NEEDS_HUMAN_HUMAN_ACTION_NEEDED;
            Question {
                criteria,
                ..catalog_question(language, key, &values)
            }
        }
        Condition::ReturnsUsedUp { gate, number } => {
            let (document, upstream, downstream) = match gate {
                Gate::Intent => ("intent.md", "intake", "spec-writer"),
                Gate::Spec => ("spec.md", "spec-writer", "builder"),
            };
            let ordinal = ordinal(language, *number);
            let values = [
                ("downstream", downstream),
                ("upstream", upstream),
                ("document", document),
                ("ordinal", &ordinal),
                ("task", place.task),
            ];
            let key = key::NEEDS_HUMAN_RETURNS_USED_UP;
            catalog_question(language, key, &values)
        }
    };
    vec![question]
}

/// The questions of a task whose stage is in the Needs human column.
pub(super) fn read(stage: &Stage, snapshot: &TaskSnapshot, place: &Place<'_>) -> Vec<Question> {
    match stage {
        Stage::NeedsHuman(Waiting::Open { visit, .. }) => {
            reading::visits(text(snapshot, "needs-human.md"))
                .into_iter()
                .find(|found| found.number == *visit && !found.answered)
                .map(|found| {
                    found
                        .questions
                        .iter()
                        .map(|block| records::question(block))
                        .collect()
                })
                .unwrap_or_default()
        }
        Stage::NeedsHuman(Waiting::Missing(condition)) => pending(condition, snapshot, place),
        Stage::Error(problem) => {
            let (cause, action) =
                problem.message(place.language, place.task, place.folder, place.project_file);
            vec![Question {
                text: cause,
                context: action,
                ..Question::default()
            }]
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use argani_messages::{Language, key};

    use super::{Question, catalog_question};

    #[test]
    fn asks_nothing_for_an_entry_of_another_kind() {
        let found = catalog_question(Language::En, key::TASK_UNREADABLE_TITLE, &[]);
        assert_eq!(found, Question::default());
    }
}
