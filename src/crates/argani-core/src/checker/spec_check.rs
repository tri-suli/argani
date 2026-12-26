//! `spec-check.md`: whether the cause of a rework is the spec or the implementation.

use argani_messages::key;

use super::document::{Document, Line, field};
use super::shape::{is_filler, item};
use super::violation::Report;
use super::{Context, Moment};

const CHANGES: &str = "Changes";
/// The files that a spec check may change.
const COPIED: [&str; 2] = ["spec.md", "verification.md"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Cause {
    Spec,
    Implementation,
}

pub(super) fn check(
    round: u32,
    document: &Document,
    context: &Context<'_>,
    moment: Moment<'_>,
    report: &mut Report,
) {
    let round = round.to_string();
    let written = document.head_values("Round");
    if !matches!(written.as_slice(), [(_, value)] if *value == round) {
        report
            .add(key::ROUND_LINE_INVALID)
            .line(written.last().map(|(line, _)| *line))
            .value("round", round.clone());
    }
    let cause = cause(document);
    let changed = cause.and_then(|cause| changed_files(cause, document));
    let writing = matches!(moment, Moment::Write(_));
    for problem in problems(cause, changed.as_deref(), document, context, writing) {
        report
            .add(key::SPEC_CHECK_INVALID)
            .value("round", round.clone())
            .value("problem", problem);
    }
    for problem in copy_problems(changed.as_deref(), context, writing) {
        report
            .add(key::SPEC_BEFORE_INVALID)
            .value("round", round.clone())
            .value("problem", problem);
    }
}

pub(super) fn cause(document: &Document) -> Option<Cause> {
    match document.head_values("Cause")[..] {
        [(_, "spec")] => Some(Cause::Spec),
        [(_, "implementation")] => Some(Cause::Implementation),
        _ => None,
    }
}

/// The files that a lawful `Changed:` names for `cause`.
fn changed_files(cause: Cause, document: &Document) -> Option<Vec<&str>> {
    let [(_, value)] = document.head_values("Changed")[..] else {
        return None;
    };
    if cause == Cause::Implementation {
        return (value == "none").then(Vec::new);
    }
    let mut files: Vec<&str> = value.split(',').map(str::trim).collect();
    files.sort_unstable();
    let repeated = files.windows(2).any(|pair| pair[0] == pair[1]);
    let known = files.iter().all(|file| COPIED.contains(file));
    (known && !repeated).then_some(files)
}

fn changes_match(cause: Cause, document: &Document) -> bool {
    let lines: Vec<&Line> = document
        .section(CHANGES)
        .into_iter()
        .filter(|line| !line.blank())
        .collect();
    match cause {
        Cause::Spec => {
            // Other lines introduce the items or continue one.
            let changes: Vec<&str> = lines
                .iter()
                .filter(|line| !line.code)
                .filter_map(|line| item(&line.text))
                .collect();
            !changes.iter().any(|change| is_filler(change))
                && changes
                    .iter()
                    .any(|change| COPIED.iter().any(|file| change.contains(file)))
        }
        Cause::Implementation => {
            matches!(lines.as_slice(), [only] if only.text.trim() == "None")
        }
    }
}

fn problems(
    cause: Option<Cause>,
    changed: Option<&[&str]>,
    document: &Document,
    context: &Context<'_>,
    writing: bool,
) -> Vec<&'static str> {
    let reason = matches!(
        document.head_values("Reason").as_slice(),
        [(_, value)] if !is_filler(value)
    );
    let changes =
        cause.is_none_or(|cause| !document.has_section(CHANGES) || changes_match(cause, document));
    let approved_spec = writing
        && cause == Some(Cause::Spec)
        && !matches!(
            Document::read(context.spec).head_values("Status")[..],
            [(_, "draft")]
        );
    [
        (cause.is_none(), "Cause:"),
        (cause.is_some() && changed.is_none(), "Changed:"),
        (!reason, "Reason:"),
        (!changes, "## Changes"),
        (approved_spec, "Status: draft"),
    ]
    .into_iter()
    .filter_map(|(broken, problem)| broken.then_some(problem))
    .collect()
}

/// The content without the `Status:` line of its head, which a rewrite of the spec resets.
fn without_status(content: &str) -> Vec<&str> {
    let mut head = true;
    content
        .lines()
        .filter(|line| {
            head &= !line.starts_with("## ");
            !(head && field(line, "Status").is_some())
        })
        .collect()
}

/// The copies that are missing, or, while writing, that disagree with `Changed:`.
fn copy_problems(
    changed: Option<&[&str]>,
    context: &Context<'_>,
    writing: bool,
) -> Vec<&'static str> {
    let spec = context
        .spec_before
        .map(|before| without_status(before) != without_status(context.spec));
    let verification = context
        .verification_before
        .map(|before| !before.lines().eq(context.verification.lines()));
    [
        ("spec.md", "spec-before.md", spec),
        ("verification.md", "verification-before.md", verification),
    ]
    .into_iter()
    .filter_map(|(file, copy, differs)| match differs {
        None => Some(copy),
        Some(differs) => changed
            .filter(|changed| writing && changed.contains(&file) != differs)
            .map(|_| file),
    })
    .collect()
}

#[cfg(test)]
mod tests;
