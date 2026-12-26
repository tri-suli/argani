//! Checks the form and content of task artifacts. It writes nothing and reads nothing: the caller
//! hands over the file and whatever else a rule needs.

mod acceptance;
mod approvable;
mod artifact;
mod command;
mod document;
mod intent;
mod plain;
mod questions;
pub(crate) mod reading;
pub(crate) mod records;
mod returns;
mod review;
mod shape;
mod spec_check;
mod task_folder;
mod template;
mod verification;
mod violation;

#[cfg(test)]
mod corpus {
    pub(super) mod tests;
}
#[cfg(test)]
mod tests;

#[cfg(test)]
impl Context<'_> {
    /// A context with nothing in it, for tests to fill in.
    pub(super) const EMPTY: Self = Context {
        intent: "",
        spec: "",
        verification: "",
        spec_before: None,
        verification_before: None,
        task_files: &[],
        criteria_limit: DEFAULT_CRITERIA_LIMIT,
        human_reasons: &[],
        evidence: &[],
        answers: &[],
    };
}

use argani_messages::{Key, key};

use document::Document;
use shape::Shape;

pub(crate) use approvable::Approval;
pub use artifact::{Artifact, Gate};
pub(crate) use artifact::{return_file, round_file};
pub use records::human_action_list;
pub use task_folder::{is_binary_written, time_limit, unknown_files};
pub use template::template;

/// Whether `program` is an executable on `PATH`, or, when it names a folder, one below
/// `directory`. Nothing is run.
pub fn program_exists(program: &str, directory: &std::path::Path) -> bool {
    let runs = |path: std::path::PathBuf| {
        std::fs::metadata(path)
            .is_ok_and(|found| found.is_file() && argani_platform::file::is_executable(&found))
    };
    if program.contains('/') {
        return runs(directory.join(program));
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path).any(|folder| runs(directory.join(folder).join(program)))
}
pub(crate) use verification::{Method, collapsed};
pub(crate) use violation::Report;
pub use violation::Violation;

pub const DEFAULT_CRITERIA_LIMIT: u32 = 10;

/// Text of a working file with its secrets already redacted. Only the redaction of this crate can
/// make one, so that unredacted text cannot be compared with recorded evidence.
pub struct Redacted(pub(crate) String);

/// The content of the file to check, as the caller found it.
#[derive(Clone, Copy, Debug)]
pub enum Source<'a> {
    Missing,
    Unreadable,
    Bytes(&'a [u8]),
}

/// What a rule needs besides the file itself. Each rule reads only its own fields.
#[derive(Clone, Copy, Debug)]
pub struct Context<'a> {
    /// `intent.md`, or empty.
    pub intent: &'a str,
    /// `spec.md`, or empty.
    pub spec: &'a str,
    /// `verification.md`, or empty.
    pub verification: &'a str,
    /// `spec-before.md` of the round, when it exists.
    pub spec_before: Option<&'a str>,
    /// `verification-before.md` of the round, when it exists.
    pub verification_before: Option<&'a str>,
    /// Every file of the task folder, relative with `/` separators.
    pub task_files: &'a [&'a str],
    /// Criteria limit of the project, [`DEFAULT_CRITERIA_LIMIT`] when it sets none.
    pub criteria_limit: u32,
    /// Reasons for `human-action` that the project configuration adds.
    pub human_reasons: &'a [&'a str],
    /// The files of `evidence/` of the round.
    pub evidence: &'a [EvidenceFile<'a>],
    /// The human answers recorded for the `human-action` criteria of the round.
    pub answers: &'a [HumanAnswer<'a>],
}

/// A file below `evidence/` of a review round.
#[derive(Clone, Copy, Debug)]
pub struct EvidenceFile<'a> {
    /// Relative to the round folder, such as `evidence/ac-1-output.log`.
    pub path: &'a str,
    pub size: u64,
    /// Needed at [`Moment::Write`] and [`Moment::Audit`], where `None` means unreadable.
    pub content: Option<&'a [u8]>,
}

/// The result a human gave for one criterion in one Needs human visit.
#[derive(Clone, Copy, Debug)]
pub struct HumanAnswer<'a> {
    pub visit: u32,
    pub criterion: u32,
    pub passed: bool,
    /// Empty when there is no note.
    pub note: &'a str,
}

/// What only exists while an artifact is being written or accepted.
#[derive(Clone, Copy)]
pub struct Environment<'a> {
    /// Whether a program is on `PATH`, or a path is a file of the working directory.
    pub program_exists: &'a dyn Fn(&str) -> bool,
    /// Whether an image capture tool was detected.
    pub screenshot_tool: bool,
    /// Criteria whose quotes are being recorded now.
    pub recorded_criteria: &'a [u32],
    /// A file of the working directory, redacted as recorded evidence is.
    pub working_file: &'a dyn Fn(&str) -> Option<Redacted>,
}

/// When the checker runs; some rules apply only at some of these.
#[derive(Clone, Copy)]
pub enum Moment<'a> {
    /// The writer of the file has just finished.
    Write(&'a Environment<'a>),
    /// A binary action is about to accept the artifact.
    Action(&'a Environment<'a>),
    /// The stage of the task is being derived.
    Stage,
    /// The audit of a Done task.
    Audit,
}

/// Whether line 1 of `content` starts with one of the verdict `words`.
pub fn has_verdict(content: &str, words: &[&str]) -> bool {
    review::word(&Document::read(content), words).is_some()
}

/// The value of the first `Status:` line of the head of `content`.
pub fn status(content: &str) -> Option<String> {
    let document = Document::read(content);
    let first = document.head_values("Status").first().copied();
    first.map(|(_, value)| value.to_owned())
}

/// Every rule that `source`, the content of `artifact`, breaks at `moment`.
pub fn check(
    artifact: &Artifact,
    source: Source<'_>,
    context: &Context<'_>,
    moment: Moment<'_>,
) -> Vec<Violation> {
    let mut report = Report::new(artifact.path());
    let content = match source {
        Source::Missing => Err(key::FILE_MISSING),
        Source::Unreadable => Err(key::FILE_UNREADABLE),
        Source::Bytes(bytes) => std::str::from_utf8(bytes).map_err(|_| key::FILE_UNREADABLE),
    };
    let content = match content {
        Ok(content) => content,
        Err(rule) => {
            report.add(rule);
            return report.found;
        }
    };
    let document = Document::read(content);
    shape(artifact).check(artifact, &document, &mut report);
    // Whether the artifact, or the spec that approves it, is still a draft.
    let mut draft = false;
    match artifact {
        Artifact::Intent => {
            draft = approvable::is_draft(&document);
            approvable::check(Gate::Intent, &document, context, moment, &mut report);
            intent::check(&document, context.criteria_limit, &mut report);
        }
        Artifact::Spec => {
            approvable::check(Gate::Spec, &document, context, moment, &mut report);
        }
        Artifact::Verification => {
            let spec = Document::read(context.spec);
            draft = approvable::is_draft(&spec);
            verification::check(&document, &spec, context, moment, &mut report);
        }
        Artifact::Plan => {}
        Artifact::Build => plain::build(&document, &mut report),
        Artifact::Decision => plain::decision(&document, context, moment, &mut report),
        Artifact::Review { checklist, .. } => review::check(&document, checklist, &mut report),
        Artifact::Acceptance { round } => {
            acceptance::check(*round, &document, context, moment, &mut report);
        }
        Artifact::SpecCheck { round } => {
            spec_check::check(*round, &document, context, moment, &mut report);
        }
        Artifact::Return { gate, number } => {
            returns::check(*gate, *number, &document, context, &mut report);
        }
    }
    report
        .found
        .retain(|violation| applies(violation.key, moment, draft));
    report.found
}

/// The rules that are limited to some moments although what they judge is always at hand. Rules
/// that need an [`Environment`] are limited by that alone.
fn applies(rule: Key, moment: Moment<'_>, draft: bool) -> bool {
    match rule {
        key::STATUS_NOT_DRAFT | key::RETURN_NOT_ALLOWED => matches!(moment, Moment::Write(_)),
        key::AC_COUNT_OVER_LIMIT | key::AC_HUMAN_REASON_INVALID => {
            matches!(moment, Moment::Write(_) | Moment::Action(_)) || draft
        }
        key::EVIDENCE_FILE_INVALID => matches!(moment, Moment::Write(_) | Moment::Audit),
        _ => true,
    }
}

fn shape(artifact: &Artifact) -> Shape {
    let plain = Shape {
        placeholders: true,
        ..Shape::default()
    };
    match artifact {
        Artifact::Intent => Shape {
            title: Some("Intent"),
            closing: "=== END OF INTENT ===",
            dated: true,
            required: &[
                "Problem",
                "Desired outcome",
                "Affected users and systems",
                "Constraints",
                "Acceptance criteria",
                "Out of scope",
                "Open questions",
                "Questions for human",
            ],
            ..plain
        },
        Artifact::Spec => Shape {
            title: Some("Spec"),
            closing: "=== END OF SPEC ===",
            dated: true,
            required: &[
                "Summary",
                "Approach",
                "Affected areas",
                "Flagged concerns",
                "Open questions carried forward",
                "Questions for human",
                "Out of scope",
            ],
            forbidden: &["Acceptance criteria mapping"],
            ..plain
        },
        Artifact::Verification => Shape {
            title: Some("Verification"),
            closing: "=== END OF VERIFICATION ===",
            dated: true,
            ..plain
        },
        Artifact::Plan => Shape {
            title: Some("Plan"),
            closing: "=== END OF PLAN ===",
            dated: true,
            required: &["Files that change", "Order of work", "Risks"],
            forbidden: &["Proof"],
            ..plain
        },
        Artifact::Build => Shape {
            title: Some("Build"),
            closing: "=== END OF BUILD ===",
            dated: true,
            required: &[
                "What was done",
                "Verification output",
                "Deviations from plan",
                "Questions for human",
            ],
            forbidden: &["Pending human verification"],
            ..plain
        },
        Artifact::Decision => Shape {
            closing: "=== END OF DECISION ===",
            required: &["Summary", "Questions for human"],
            forbidden: &["Human verification before merge"],
            ..Shape::default()
        },
        Artifact::Review { .. } => Shape {
            closing: "=== END OF REVIEW ===",
            ..Shape::default()
        },
        Artifact::Acceptance { .. } => Shape {
            title: Some("Acceptance"),
            closing: "=== END OF ACCEPTANCE ===",
            ..plain
        },
        Artifact::SpecCheck { .. } => Shape {
            title: Some("Spec check"),
            closing: "=== END OF SPEC CHECK ===",
            required: &["Changes"],
            ..plain
        },
        Artifact::Return { gate, .. } => Shape {
            title: Some(match gate {
                Gate::Intent => "Intent return",
                Gate::Spec => "Spec return",
            }),
            closing: "=== END OF RETURN ===",
            required: &["Problems"],
            ..plain
        },
    }
}
