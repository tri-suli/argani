//! What the stage of a task is derived from, read by the same rules that check the files, so that
//! no second parser is needed.
//!
//! The content of an Agent's artifact must already have passed the checker: nothing is judged again
//! here, so an unlawful `Return:` reads as 0 and a criterion with two entries takes the last one.

use std::collections::BTreeMap;

use crate::home::Risk;

use super::approvable::{self, Approval};
use super::artifact::positive;
use super::document::{Document, field};
use super::spec_check::{self, Cause};
use super::verification::{self, Method};
use super::{acceptance, questions, review};

/// One `## Visit <n>` of `needs-human.md`.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Visit {
    pub(crate) number: u32,
    pub(crate) reason: String,
    /// The pending stage, as its `Stage:` line names it.
    pub(crate) stage: String,
    pub(crate) round: Option<u32>,
    pub(crate) source: String,
    /// An entry without a filled `Answered:` is open.
    pub(crate) answered: bool,
    /// `Asked:` and `Answered:` as written.
    pub(crate) asked: String,
    pub(crate) answered_at: String,
    /// The archive of a revision closed the entry without an answer.
    pub(crate) superseded: bool,
    /// Each question block without its answer.
    pub(crate) questions: Vec<String>,
    /// The `AC-n PASS|FAIL` answers to a human action, and their note.
    pub(crate) results: Vec<(u32, bool)>,
    pub(crate) note: String,
}

fn human_result(text: &str) -> Option<(u32, bool)> {
    let (criterion, result) = text.trim().split_once(' ')?;
    let passed = match result {
        "PASS" => true,
        "FAIL" => false,
        _ => return None,
    };
    Some((positive(criterion.strip_prefix("AC-")?)?, passed))
}

/// One criterion that needs an action of the human, as `verification.md` writes it.
pub(crate) struct HumanStep {
    pub(crate) number: u32,
    pub(crate) claim: String,
    pub(crate) reason: String,
    pub(crate) steps: String,
    pub(crate) observable: String,
    pub(crate) fails_when: String,
}

/// The entries of `verification.md` for `criteria`.
pub(crate) fn human_steps(content: &str, criteria: &[u32]) -> Vec<HumanStep> {
    let document = Document::read(content);
    verification::entries(&document)
        .iter()
        .filter(|entry| criteria.contains(&entry.number))
        .map(|entry| {
            let value = |key| {
                entry
                    .values(key)
                    .first()
                    .copied()
                    .unwrap_or_default()
                    .to_owned()
            };
            HumanStep {
                number: entry.number,
                claim: entry.claim.clone(),
                reason: value("Reason"),
                steps: value("Steps"),
                observable: value("Observable"),
                fails_when: value("Fails when"),
            }
        })
        .collect()
}

/// The problems of a gate return, each without its list mark.
pub(crate) fn problems(content: &str) -> Vec<String> {
    Document::read(content)
        .section("Problems")
        .iter()
        .filter(|line| !line.code)
        .filter_map(|line| line.text.strip_prefix("- "))
        .map(str::to_owned)
        .collect()
}

/// The line, from 1, where each question of the last visit of `needs-human.md` begins.
pub(crate) fn question_lines(content: &str) -> Vec<usize> {
    let document = Document::read(content);
    let body = document
        .sections()
        .last()
        .map_or(&[][..], |(_, _, body)| body);
    body.iter()
        .filter(|line| !line.code && field(&line.text, "Question").is_some())
        .map(|line| line.number)
        .collect()
}

/// The line, from 1, of the `Status:` of the head.
pub(crate) fn status_line(content: &str) -> Option<usize> {
    let document = Document::read(content);
    document
        .head_values("Status")
        .first()
        .map(|(line, _)| *line)
}

/// Every visit of `needs-human.md`.
pub(crate) fn visits(content: &str) -> Vec<Visit> {
    let document = Document::read(content);
    document
        .sections()
        .filter_map(|(_, name, body)| {
            let number = positive(name.strip_prefix("Visit ")?)?;
            let value = |key| verification::values(body, key).first().copied();
            let text = |key| value(key).unwrap_or_default().to_owned();
            let mut results = Vec::new();
            let mut note = String::new();
            for line in body.iter().filter(|line| !line.code) {
                let answers = field(&line.text, "Answer").and_then(|answer| {
                    answer
                        .split(',')
                        .map(human_result)
                        .collect::<Option<Vec<_>>>()
                });
                if let Some(answers) = answers {
                    results.extend(answers);
                    if let Some(block) = document.block_after(line.number) {
                        note.clone_from(&block.content);
                    }
                }
            }
            Some(Visit {
                number,
                reason: text("Reason"),
                stage: text("Stage"),
                round: value("Round").and_then(|round| round.parse().ok()),
                source: text("Source"),
                answered: value("Answered").is_some_and(|value| !value.is_empty()),
                asked: text("Asked"),
                answered_at: text("Answered"),
                superseded: value("Superseded").is_some(),
                questions: questions::recorded_texts(body),
                results,
                note,
            })
        })
        .collect()
}

/// The checklists of `checklists.md` of `round`; `None` when it does not have that form.
pub(crate) fn checklists(content: &str, round: u32) -> Option<Vec<&str>> {
    let mut lines = content.lines().map(str::trim_end);
    if lines.next()? != format!("# Checklists: round {round}") {
        return None;
    }
    let names: Option<Vec<&str>> = lines
        .filter(|line| !line.is_empty())
        .map(|line| {
            line.strip_prefix("- ")
                .filter(|name| !name.is_empty() && !name.contains(['/', ' ']))
        })
        .collect();
    names.filter(|names| !names.is_empty())
}

/// The one `Round:` of the head, as `decision.md` and `handover.md` name it.
pub(crate) fn round(content: &str) -> Option<u32> {
    match Document::read(content).head_values("Round")[..] {
        [(_, value)] => positive(value),
        _ => None,
    }
}

/// The `Round:` of a `handover.md` that has its `Completed:`.
pub(crate) fn handover_round(content: &str) -> Option<u32> {
    let completed = Document::read(content).lines.iter().any(|line| {
        !line.code && field(&line.text, "Completed").is_some_and(|value| !value.is_empty())
    });
    round(content).filter(|_| completed)
}

/// Whether `build.md` has `## Rework after round <round>`.
pub(crate) fn reworked(build: &str, round: u32) -> bool {
    Document::read(build).has_section(&format!("Rework after round {round}"))
}

/// The status of `intent.md` or `spec.md`; `None` when its line is not lawful.
pub(crate) fn status(content: &str) -> Option<Approval> {
    approvable::approval(&Document::read(content))
}

/// The verdict word of a review file.
pub(crate) fn review_verdict(content: &str) -> Option<&'static str> {
    review::word(&Document::read(content), &["PASS", "CHANGES"])
}

/// The verdict word of `decision.md`.
pub(crate) fn decision_verdict(content: &str) -> Option<&'static str> {
    review::word(&Document::read(content), &["APPROVE", "ESCALATE"])
}

/// The findings of a review file, one line each.
pub(crate) fn findings(content: &str) -> Vec<String> {
    review::items(&Document::read(content))
        .map(|line| line.text.trim().to_owned())
        .collect()
}

/// Whether each criterion of `acceptance.md` passed.
pub(crate) fn results(content: &str) -> BTreeMap<u32, bool> {
    acceptance::results(&Document::read(content))
}

/// The method of each criterion of `verification.md`.
pub(crate) fn methods(content: &str) -> BTreeMap<u32, Method> {
    verification::entries(&Document::read(content))
        .iter()
        .filter_map(|entry| Some((entry.number, entry.method()?)))
        .collect()
}

/// Each question block for the human, as written.
pub(crate) fn questions(content: &str) -> Vec<String> {
    questions::texts(&Document::read(content))
}

/// Whether a recorded question block has a text as its question.
pub(crate) fn asks(block: &str) -> bool {
    questions::asks(block)
}

/// The `Choice:` of a question block and the number of its options; code blocks do not count.
pub(crate) fn choice(block: &str) -> (Option<String>, usize) {
    let document = Document::read(block);
    let lines = document.lines.iter().filter(|line| !line.code);
    let kind = lines
        .clone()
        .find_map(|line| field(&line.text, "Choice"))
        .map(str::to_owned);
    let options = lines.filter(|line| questions::numbered(&line.text).is_some());
    (kind, options.count())
}

/// The `Risk:` of an approved intent.
pub(crate) fn approved_risk(intent: &str) -> Option<Risk> {
    let document = Document::read(intent);
    approvable::approval(&document).filter(|approval| *approval != Approval::Draft)?;
    match document.head_values("Risk")[..] {
        [(_, "low")] => Some(Risk::Low),
        [(_, "medium")] => Some(Risk::Medium),
        [(_, "high")] => Some(Risk::High),
        _ => None,
    }
}

/// The `Cause:` of `spec-check.md`.
#[cfg_attr(not(test), expect(dead_code, reason = "read by the factory step"))]
pub(crate) fn cause(content: &str) -> Option<Cause> {
    spec_check::cause(&Document::read(content))
}

/// The `Return:` that a document answers; 0 when it names none.
pub(crate) fn return_number(content: &str) -> u32 {
    match Document::read(content).head_values("Return")[..] {
        [(_, value)] => positive(value).unwrap_or_default(),
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::{Approval, Cause, Method, Visit};

    #[test]
    fn reads_no_risk_that_the_product_does_not_know() {
        let intent = |risk: &str| {
            format!("# Intent: x\n\nStatus: approved by argani on 2026-12-05\nRisk: {risk}\n")
        };
        assert_eq!(super::approved_risk(&intent("low")), Some(super::Risk::Low));
        assert_eq!(super::approved_risk(&intent("huge")), None);
    }

    #[test]
    fn reads_what_the_checker_judges() {
        for (line, status) in [
            ("Status: draft", Some(Approval::Draft)),
            (
                "Status: approved by argani on 2026-12-03",
                Some(Approval::Argani),
            ),
            (
                "Status: approved by human on 2026-12-03",
                Some(Approval::Human),
            ),
            ("Status: approved", None),
            ("Status: approved by argani", None),
            ("Status: approved by me on 2026-12-03", None),
            ("", None),
        ] {
            assert_eq!(super::status(line), status, "{line}");
        }
        assert_eq!(super::review_verdict("CHANGES why\n"), Some("CHANGES"));
        assert_eq!(super::review_verdict("APPROVE\n"), None);
        assert_eq!(super::decision_verdict("ESCALATE why\n"), Some("ESCALATE"));
        assert_eq!(super::decision_verdict("PASS\n"), None);
        let acceptance = "## AC-1\nResult: PASS\n## AC-2\nResult: FAIL\n## AC-3\nResult: ?\n";
        assert_eq!(
            super::results(acceptance).into_iter().collect::<Vec<_>>(),
            [(1, true), (2, false)]
        );
        let verification = "## AC-1: a\nMethod: command\n## AC-2: b\nMethod: x\n";
        assert_eq!(
            super::methods(verification).into_iter().collect::<Vec<_>>(),
            [(1, Method::Command)]
        );
        let asked = "## Questions for human\nQuestion: a?\nContext: b.\n\nQuestion: c?\n";
        assert_eq!(
            super::questions(asked),
            ["Question: a?\nContext: b.", "Question: c?"]
        );
        assert_eq!(super::questions("## Questions for human\nNone\n").len(), 0);
        assert_eq!(super::cause("Cause: spec\n"), Some(Cause::Spec));
        assert_eq!(
            super::cause("Cause: implementation\n"),
            Some(Cause::Implementation)
        );
        assert_eq!(super::return_number("Return: 2\n"), 2);
        assert_eq!(super::return_number("Return: x\n"), 0);
        assert_eq!(super::return_number(""), 0);
        assert_eq!(super::round("APPROVE\nRound: 2\n"), Some(2));
        assert_eq!(super::round("Round: 1\nRound: 2\n"), None);
        assert!(super::reworked("## Rework after round 2\n", 2));
        assert!(!super::reworked("```\n## Rework after round 2\n```\n", 2));
    }

    #[test]
    fn reads_the_files_that_only_the_binary_writes() {
        let listed = "# Checklists: round 2\r\n\n- code\n- ui-design\n";
        assert_eq!(
            super::checklists(listed, 2),
            Some(vec!["code", "ui-design"])
        );
        for content in [
            "",
            "# Checklists: round 1\n- code\n",
            "# Checklists: round 2\n",
            "# Checklists: round 2\ncode\n",
            "# Checklists: round 2\n- \n",
            "# Checklists: round 2\n- a/b\n",
        ] {
            assert_eq!(super::checklists(content, 2), None, "{content:?}");
        }
        let handover = "# Handover: a\n\nRound: 2\n\n## merge\nBy: human\n\nCompleted: x\n";
        assert_eq!(super::handover_round(handover), Some(2));
        for content in ["Round: 2\n", "Round: 2\nCompleted:\n", "Completed: x\n"] {
            assert_eq!(super::handover_round(content), None, "{content:?}");
        }
    }

    #[test]
    fn keeps_the_code_of_a_question_but_reads_no_field_in_it() {
        let block = "Question: a?\nContext: b.\n```\nQuestion: x\nAnswer: y\n```";
        let asked = format!("## Questions for human\n{block}\n");
        assert_eq!(super::questions(&asked), [block]);
        let visits = super::visits(&format!("## Visit 1\n{block}\nAnswer: z\nAnswered: now\n"));
        assert_eq!(visits[0].questions, [block]);
    }

    #[test]
    fn an_empty_answered_line_leaves_the_entry_open() {
        assert!(!super::visits("## Visit 1\nAnswered:\n")[0].answered);
    }

    #[test]
    fn reads_each_needs_human_visit() {
        let content = "# Needs human: a\n\n## Visit 1\nReason: agent-question\n\
            Stage: needs-intake\nSource: intent.md\nQuestion: a?\nContext: b.\n\
            Choice: single\n1. x\n2. y\nAnswer: 2\nQuestion: c?\nContext: d.\n\
            Answer: text\n~~~text\n## Visit 9\n~~~\nAnswered: now\nVia: cli\n\n\
            ## Visit 2\nReason: human-action-needed\nStage: needs-review\nRound: 0\n\
            Source: verification.md\nAnswer: AC-4 FAIL, AC-5 PASS\n~~~text\nbad\n~~~\n\
            ## Visit 3\nAnswer: AC-1 PASS\nAnswer: AC-1 WAIT\nAnswer: AC-x PASS\n\
            Answer: 1 PASS\n## Visit x\n";
        let visits = super::visits(content);
        let asked = Visit {
            number: 1,
            reason: "agent-question".to_owned(),
            stage: "needs-intake".to_owned(),
            round: None,
            source: "intent.md".to_owned(),
            answered: true,
            asked: String::new(),
            answered_at: "now".to_owned(),
            superseded: false,
            questions: vec![
                "Question: a?\nContext: b.\nChoice: single\n1. x\n2. y".to_owned(),
                "Question: c?\nContext: d.".to_owned(),
            ],
            results: Vec::new(),
            note: String::new(),
        };
        let acted = Visit {
            number: 2,
            reason: "human-action-needed".to_owned(),
            stage: "needs-review".to_owned(),
            round: Some(0),
            source: "verification.md".to_owned(),
            answered: false,
            asked: String::new(),
            answered_at: String::new(),
            superseded: false,
            questions: Vec::new(),
            results: vec![(4, false), (5, true)],
            note: "bad\n".to_owned(),
        };
        assert_eq!(visits[..2], [asked, acted]);
        // Only whole `AC-n` results count, and a result needs no note.
        assert_eq!(visits[2].results, [(1, true)]);
        assert_eq!((visits.len(), visits[2].note.as_str()), (3, ""));
    }
}
