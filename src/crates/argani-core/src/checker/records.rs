//! What the board shows of the files of a task. Nothing here judges a file: a part that is not
//! there or cannot be read is left empty.

use std::collections::BTreeMap;

use argani_messages::{Body, Context, Key, Language, entry, fill};
use serde::Serialize;

use super::document::{Document, field};
use super::intent;
use super::questions::numbered;
use super::verification::{self, Method};
use crate::home::Risk;

/// A criterion that a question of kind `human-action-needed` lists.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HumanCriterion {
    pub ac: String,
    pub claim: String,
    pub steps: String,
    pub observable: String,
    pub fails_when: String,
}

/// One question for the human.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Question {
    pub text: String,
    pub context: String,
    /// `single` or `multiple`.
    pub choice: Option<String>,
    pub options: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub criteria: Vec<HumanCriterion>,
}

/// The question of a `needs-human-*` entry, filled.
pub(crate) fn catalog_question(language: Language, key: Key, values: &[(&str, &str)]) -> Question {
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

/// The number as the entries of `language` count with it.
pub(crate) fn ordinal(language: Language, number: u32) -> String {
    let suffix = match (number % 10, number % 100) {
        _ if language == Language::Id => "",
        (1, hundred) if hundred != 11 => "st",
        (2, hundred) if hundred != 12 => "nd",
        (3, hundred) if hundred != 13 => "rd",
        _ => "th",
    };
    format!("{number}{suffix}")
}

/// Which part of a question block a line without a field continues.
enum Part {
    Text,
    Context,
    Other,
}

fn append(target: &mut String, line: &str) {
    if !target.is_empty() {
        target.push('\n');
    }
    target.push_str(line);
}

/// A question block as `reading::questions` and `reading::visits` give it.
pub(crate) fn question(block: &str) -> Question {
    let mut question = Question::default();
    let mut part = Part::Other;
    let mut fenced = false;
    for line in block.lines() {
        let fence = line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~");
        fenced ^= fence;
        let plain = !fenced && !fence;
        let found = |key| field(line, key).filter(|_| plain);
        if let Some(value) = found("Question") {
            append(&mut question.text, value);
            part = Part::Text;
        } else if let Some(value) = found("Context") {
            append(&mut question.context, value);
            part = Part::Context;
        } else if let Some(value) = found("Choice") {
            question.choice = Some(value.to_owned());
            part = Part::Other;
        } else if let Some((ac, claim)) = line
            .split_once(": ")
            .filter(|(ac, _)| plain && ac.starts_with("AC-"))
        {
            question.criteria.push(HumanCriterion {
                ac: ac.to_owned(),
                claim: claim.to_owned(),
                ..HumanCriterion::default()
            });
            part = Part::Other;
        } else if let (Some(value), Some(criterion)) =
            (found("Steps"), question.criteria.last_mut())
        {
            criterion.steps = value.to_owned();
        } else if let (Some(value), Some(criterion)) =
            (found("Observable"), question.criteria.last_mut())
        {
            criterion.observable = value.to_owned();
        } else if let (Some(value), Some(criterion)) =
            (found("Fails when"), question.criteria.last_mut())
        {
            criterion.fails_when = value.to_owned();
        } else if let Some((_, option)) =
            numbered(line).filter(|_| plain && question.choice.is_some())
        {
            question.options.push(option.to_owned());
        } else {
            match part {
                Part::Text => append(&mut question.text, line),
                Part::Context => append(&mut question.context, line),
                Part::Other => {}
            }
        }
    }
    question
}

/// The `human-action` criteria with the numbers `wanted`, and the `Reason:` of each once.
pub(crate) fn human_criteria(content: &str, wanted: &[u32]) -> (Vec<HumanCriterion>, Vec<String>) {
    let document = Document::read(content);
    let mut reasons: Vec<String> = Vec::new();
    let criteria = verification::entries(&document)
        .iter()
        .filter(|entry| wanted.contains(&entry.number))
        .map(|entry| {
            let value = |key| entry.values(key).first().copied().unwrap_or_default();
            let reason = value("Reason").to_owned();
            if !reason.is_empty() && !reasons.contains(&reason) {
                reasons.push(reason);
            }
            HumanCriterion {
                ac: format!("AC-{}", entry.number),
                claim: entry.claim.clone(),
                steps: value("Steps").to_owned(),
                observable: value("Observable").to_owned(),
                fails_when: value("Fails when").to_owned(),
            }
        })
        .collect();
    (criteria, reasons)
}

/// Each `human-action` criterion of `verification.md` with its `Reason:` and `Steps:`, as the
/// notice of an approved spec names them (FR-FAC-012).
pub fn human_action_list(content: &str) -> Vec<(String, String)> {
    verification::entries(&Document::read(content))
        .iter()
        .filter(|entry| entry.method() == Some(Method::HumanAction))
        .map(|entry| {
            let value = |key| entry.values(key).first().copied().unwrap_or_default();
            let ac = format!("AC-{}", entry.number);
            let detail = format!("{ac} ({}): {}", value("Reason"), value("Steps"));
            (ac, detail)
        })
        .collect()
}

/// How many criteria of `verification.md` need an action of the human.
pub(crate) fn human_action_count(content: &str) -> usize {
    verification::entries(&Document::read(content))
        .iter()
        .filter(|entry| entry.method() == Some(Method::HumanAction))
        .count()
}

/// How many criteria `intent.md` numbers; `None` when it has none to count.
pub(crate) fn criteria_count(content: &str) -> Option<usize> {
    Some(intent::criteria(&Document::read(content)).len()).filter(|count| *count > 0)
}

/// The one `Risk:` of an intent.
pub(crate) fn risk(content: &str) -> Option<Risk> {
    match Document::read(content).head_values("Risk")[..] {
        [(_, "low")] => Some(Risk::Low),
        [(_, "medium")] => Some(Risk::Medium),
        [(_, "high")] => Some(Risk::High),
        _ => None,
    }
}

/// The first `Date:` of `revise-note.md`.
pub(crate) fn revision_date(content: &str) -> Option<String> {
    let document = Document::read(content);
    let found = document.head_values("Date").first().map(|(_, date)| *date);
    found.map(str::to_owned)
}

/// One `## <step>` of `handover.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct HandoverStep {
    pub step: String,
    pub by: Option<String>,
    pub result: Option<String>,
    pub link: Option<String>,
}

/// `handover.md`. `link` and `note` are of the file, for the answer `DONE` of the human.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Handover {
    pub round: Option<u32>,
    pub method: Option<String>,
    pub via: Option<String>,
    pub completed: bool,
    pub completed_at: Option<String>,
    pub steps: Vec<HandoverStep>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

pub(crate) fn handover(content: &str) -> Handover {
    let document = Document::read(content);
    let head = |key| {
        let found = document.head_values(key).first().map(|(_, value)| *value);
        found.map(str::to_owned)
    };
    let steps = document
        .sections()
        .map(|(_, name, body)| {
            let value = |key| {
                let found = verification::values(body, key).first().copied();
                found.map(str::to_owned)
            };
            HandoverStep {
                step: name.to_owned(),
                by: value("By"),
                result: value("Result"),
                link: value("Link"),
            }
        })
        .collect();
    let completed_at = verification::values(&document.lines, "Completed")
        .first()
        .filter(|value| !value.is_empty())
        .map(|value| (*value).to_owned());
    let method = head("Method");
    let by_human = method.as_deref() == Some("human");
    Handover {
        round: head("Round").and_then(|round| round.parse().ok()),
        via: head("Via"),
        completed: completed_at.is_some(),
        completed_at,
        steps,
        link: head("Link").filter(|_| by_human),
        note: document
            .first_block()
            .filter(|_| by_human)
            .map(|note| note.trim_end().to_owned()),
        method,
    }
}

/// One `## <time>` of `time-limit.md`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LimitChange {
    pub at: String,
    pub from: Option<String>,
    pub to: Option<String>,
    pub reason: Option<String>,
}

pub(crate) fn limit_changes(content: &str) -> Vec<LimitChange> {
    Document::read(content)
        .sections()
        .map(|(_, at, body)| {
            let value = |key| {
                let found = verification::values(body, key).first().copied();
                found.map(str::to_owned)
            };
            LimitChange {
                at: at.to_owned(),
                from: value("From"),
                to: value("To"),
                reason: value("Reason"),
            }
        })
        .collect()
}

/// The findings of a review file by severity, `Important` and `Nit`.
pub(crate) fn severities(findings: &[String]) -> (usize, usize) {
    let mut counts = BTreeMap::new();
    for finding in findings {
        let severity = finding
            .strip_prefix("- [")
            .and_then(|rest| rest.split_once(']'));
        if let Some((severity, _)) = severity {
            *counts.entry(severity).or_insert(0) += 1;
        }
    }
    let count = |severity| counts.get(severity).copied().unwrap_or(0);
    (count("Important"), count("Nit"))
}

#[cfg(test)]
mod tests {
    use super::{Risk, human_criteria, question, risk, severities};

    #[test]
    fn leaves_out_lines_that_belong_to_no_part() {
        let found = question("stray\nQuestion: a?\nChoice: one\nnot an option");

        assert_eq!(found.text, "a?");
        assert!(found.options.is_empty());
    }

    #[test]
    fn reads_every_risk() {
        assert_eq!(risk("Risk: medium\n"), Some(Risk::Medium));
        assert_eq!(risk("Risk: high\n"), Some(Risk::High));
    }

    #[test]
    fn counts_only_findings_with_a_severity() {
        let findings = ["- [Nit] a".to_owned(), "- plain".to_owned()];

        assert_eq!(severities(&findings), (0, 1));
    }

    #[test]
    fn gives_each_reason_of_a_human_action_once() {
        let criterion = |number| {
            format!(
                "## AC-{number}: c\n\n### Verification\nMethod: human-action\n\
                 Reason: privileged-access\n\n"
            )
        };

        let (criteria, reasons) =
            human_criteria(&format!("{}{}", criterion(1), criterion(2)), &[1, 2]);

        assert_eq!(criteria.len(), 2);
        assert_eq!(reasons, ["privileged-access"]);
    }
}
