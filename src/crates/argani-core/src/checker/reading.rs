//! What the stage of a task is derived from, read by the same rules that check the files, so that
//! no second parser is needed.
//!
//! The content must already have passed the checker: nothing is judged again here, so an unlawful
//! `Return:` reads as 0 and a criterion with two entries takes the last one.
#![cfg_attr(not(test), expect(dead_code, reason = "read by the stage derivation"))]

use std::collections::BTreeMap;

use super::approvable::{self, Approval};
use super::artifact::positive;
use super::document::Document;
use super::spec_check::{self, Cause};
use super::verification::{self, Method};
use super::{acceptance, questions, review};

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

/// The `Cause:` of `spec-check.md`.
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
    use super::{Approval, Cause, Method};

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
    }
}
