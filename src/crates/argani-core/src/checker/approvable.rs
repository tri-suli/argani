//! What `intent.md` and `spec.md` share: the status, the return line, and the questions.

use argani_messages::key;

use super::artifact::{positive, return_file};
use super::document::Document;
use super::shape::is_date;
use super::violation::Report;
use super::{Context, Gate, Moment, questions};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Approval {
    Draft,
    Argani,
    Human,
}

fn read_status(value: &str) -> Option<Approval> {
    if value == "draft" {
        return Some(Approval::Draft);
    }
    let (by, date) = value.strip_prefix("approved by ")?.split_once(" on ")?;
    let by = match by {
        "argani" => Approval::Argani,
        "human" => Approval::Human,
        _ => return None,
    };
    is_date(date).then_some(by)
}

/// The status of the head, which has exactly one `Status:` line.
pub(super) fn approval(document: &Document) -> Option<Approval> {
    match document.head_values("Status")[..] {
        [(_, value)] => read_status(value),
        _ => None,
    }
}

/// Whether the document is not approved yet.
pub(super) fn is_draft(document: &Document) -> bool {
    matches!(approval(document), None | Some(Approval::Draft))
}

pub(super) fn check(
    gate: Gate,
    document: &Document,
    context: &Context<'_>,
    moment: Moment<'_>,
    report: &mut Report,
) {
    let line = document.head_values("Status").last().map(|(line, _)| *line);
    match approval(document) {
        Some(Approval::Draft) => {}
        Some(Approval::Argani | Approval::Human) => {
            report.add(key::STATUS_NOT_DRAFT).line(line);
        }
        None => {
            report.add(key::STATUS_INVALID).line(line);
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
        report
            .add(key::RETURN_LINE_INVALID)
            .line(written.last().map(|(line, _)| *line))
            .value("value", value)
            .value("number", largest.unwrap_or_default().to_string());
    }
}
