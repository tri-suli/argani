//! `build.md` and `decision.md`, whose rules beyond their shape are few.

use argani_messages::key;

use super::document::Document;
use super::violation::Report;
use super::{artifact::positive, questions, review};

pub(super) fn build(document: &Document, report: &mut Report) {
    const OUTPUT: &str = "Verification output";
    if document.has_section(OUTPUT) && !document.section(OUTPUT).iter().any(|line| line.code) {
        report.add(key::BUILD_OUTPUT_MISSING);
    }
    questions::check(document, report);
}

pub(super) fn decision(document: &Document, report: &mut Report) {
    let escalated = review::verdict(document, &["APPROVE", "ESCALATE"], report) == Some("ESCALATE");
    let second = document
        .first_line()
        .and_then(|first| document.lines.get(first.number));
    let lawful = matches!(
        (document.head_values("Round").as_slice(), second),
        ([(line, value)], Some(second)) if *line == second.number && positive(value).is_some()
    );
    if !lawful {
        report
            .add(key::ROUND_LINE_INVALID)
            .line(second.map(|line| line.number))
            .value("round", "<N>");
    }
    if questions::check(document, report) == 0 && escalated {
        report.add(key::ESCALATE_QUESTION_MISSING);
    }
}
