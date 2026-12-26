//! What `intent.md` and `spec.md` share: the status, the return line, and the questions.

use argani_messages::key;

use super::artifact::{positive, return_file};
use super::document::Document;
use super::shape::is_date;
use super::violation::Report;
use super::{Context, Gate, Moment, questions};

const DRAFT: &str = "draft";

/// Whether `value` is the status line value of an approved artifact.
fn is_approval(value: &str) -> bool {
    value
        .strip_prefix("approved by ")
        .and_then(|rest| {
            rest.strip_prefix("argani on ")
                .or_else(|| rest.strip_prefix("human on "))
        })
        .is_some_and(is_date)
}

/// Whether the document is not approved yet.
pub(super) fn is_draft(document: &Document) -> bool {
    !matches!(document.head_values("Status").as_slice(), [(_, value)] if is_approval(value))
}

pub(super) fn check(
    gate: Gate,
    document: &Document,
    context: &Context<'_>,
    moment: Moment<'_>,
    report: &mut Report,
) {
    match document.head_values("Status").as_slice() {
        [(_, DRAFT)] => {}
        [(line, value)] if is_approval(value) => {
            report.add(key::STATUS_NOT_DRAFT).line(*line);
        }
        _ => {
            report.add(key::STATUS_INVALID);
        }
    }
    return_line(gate, document, context, moment, report);
    questions::check(document, report);
}

fn return_line(
    gate: Gate,
    document: &Document,
    context: &Context<'_>,
    moment: Moment<'_>,
    report: &mut Report,
) {
    let largest = context
        .task_files
        .iter()
        .filter_map(|path| return_file(path))
        .filter_map(|(found, number)| (found == gate).then_some(number))
        .max();
    let written = document.head_values("Return");
    let lawful = match written.as_slice() {
        [] => !matches!(moment, Moment::Write(_)) || largest.is_none(),
        [(_, value)] => positive(value).is_some_and(|number| {
            largest.is_some_and(|largest| {
                number == largest || number < largest && !matches!(moment, Moment::Write(_))
            })
        }),
        _ => false,
    };
    if !lawful {
        let value = written.last().map_or("0", |(_, value)| value);
        let entry = report
            .add(key::RETURN_LINE_INVALID)
            .value("value", value)
            .value("number", largest.unwrap_or_default().to_string());
        if let Some((line, _)) = written.last() {
            entry.line(*line);
        }
    }
}
