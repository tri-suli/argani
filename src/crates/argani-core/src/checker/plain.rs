//! `build.md` and `decision.md`, whose rules beyond their shape are few.

use argani_messages::key;

use super::document::Document;
use super::violation::Report;
use super::{
    Context, Moment,
    artifact::{positive, round_file},
    questions, review,
};

pub(super) fn build(document: &Document, report: &mut Report) {
    const OUTPUT: &str = "Verification output";
    if document.has_section(OUTPUT) && !document.section(OUTPUT).iter().any(|line| line.code) {
        report.add(key::BUILD_OUTPUT_MISSING);
    }
    questions::check(document, report);
}

/// While it is written or accepted, `Round:` has to be the last round of the task, or an approval
/// of a later round would be there before anyone saw that round. At the other times an older
/// round is lawful: the decision is then out of date (FR-ART-014).
pub(super) fn decision(
    document: &Document,
    context: &Context<'_>,
    moment: Moment<'_>,
    report: &mut Report,
) {
    let escalated = review::verdict(document, &["APPROVE", "ESCALATE"], report) == Some("ESCALATE");
    let second = document
        .first_line()
        .and_then(|first| document.lines.get(first.number));
    let round = match (document.head_values("Round").as_slice(), second) {
        ([(line, value)], Some(second)) if *line == second.number => positive(value),
        _ => None,
    };
    let last = context
        .task_files
        .iter()
        .filter_map(|name| Some(round_file(name)?.0))
        .max();
    let current = matches!(moment, Moment::Write(_) | Moment::Action(_));
    if round.is_none() || current && round != last {
        report
            .add(key::ROUND_LINE_INVALID)
            .line(second.map(|line| line.number))
            .value(
                "round",
                last.map_or_else(|| "<N>".to_owned(), |last| last.to_string()),
            );
    }
    if questions::check(document, report) == 0 && escalated {
        report.add(key::ESCALATE_QUESTION_MISSING);
    }
}
