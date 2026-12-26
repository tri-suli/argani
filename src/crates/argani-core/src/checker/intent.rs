//! `intent.md`, and the acceptance criteria that the later artifacts repeat.

use argani_messages::key;

use super::document::{Document, Line};
use super::questions::numbered;
use super::violation::Report;

const SECTION: &str = "Acceptance criteria";
const DEFAULT_LIMIT: u32 = 10;

/// A numbered item of the criteria section; the n-th one is `AC-n`.
pub(super) struct Criterion<'a> {
    pub(super) position: u32,
    written: &'a str,
    pub(super) claim: &'a str,
    checkbox: bool,
    line: usize,
}

fn lines(document: &Document) -> impl Iterator<Item = &Line> {
    document
        .section(SECTION)
        .into_iter()
        .filter(|line| !line.code && !line.blank())
}

pub(super) fn criteria(document: &Document) -> Vec<Criterion<'_>> {
    lines(document)
        .filter_map(|line| Some((line.number, numbered(&line.text)?)))
        .zip(1..)
        .map(|((line, (written, rest)), position)| {
            let claim = rest
                .strip_prefix("[ ] ")
                .or_else(|| rest.strip_prefix("[x] "));
            Criterion {
                position,
                written,
                claim: claim.unwrap_or(rest).trim(),
                checkbox: claim.is_some(),
                line,
            }
        })
        .collect()
}

pub(super) fn check(document: &Document, limit: Option<u32>, report: &mut Report) {
    for line in lines(document).filter(|line| numbered(&line.text).is_none()) {
        report
            .add(key::AC_SHAPE_INVALID)
            .line(line.number)
            .value("line", line.number.to_string());
    }
    if !matches!(
        document.head_values("Risk")[..],
        [(_, "low" | "medium" | "high")]
    ) {
        report.add(key::RISK_INVALID);
    }
    let criteria = criteria(document);
    for criterion in &criteria {
        if !criterion.checkbox || criterion.claim.is_empty() {
            report
                .add(key::AC_SHAPE_INVALID)
                .line(criterion.line)
                .ac(criterion.position)
                .value("line", criterion.line.to_string());
        }
        if criterion.claim.to_lowercase().contains("verify:") {
            report
                .add(key::AC_VERIFY_IN_INTENT)
                .line(criterion.line)
                .ac(criterion.position);
        }
    }
    if criteria
        .iter()
        .any(|criterion| criterion.written != criterion.position.to_string())
    {
        let numbers: Vec<&str> = criteria.iter().map(|criterion| criterion.written).collect();
        report
            .add(key::AC_NUMBERING_INVALID)
            .value("count", criteria.len().to_string())
            .value("numbers", numbers.join(", "));
    }
    let limit = limit.unwrap_or(DEFAULT_LIMIT);
    if criteria.len() > usize::try_from(limit).unwrap_or(usize::MAX) {
        report
            .add(key::AC_COUNT_OVER_LIMIT)
            .value("count", criteria.len().to_string())
            .value("limit", limit.to_string());
    }
}
