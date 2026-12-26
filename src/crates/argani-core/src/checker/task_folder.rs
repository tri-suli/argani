//! The files a task folder may hold, and the duration of a time limit change.

use argani_messages::key;

use super::Moment;
use super::artifact::{Artifact, positive, round_file};
use super::violation::Violation;

/// Files that are not artifacts of the checker but belong to a task.
const OTHER_FILES: [&str; 8] = [
    "request.md",
    "handover.md",
    "needs-human.md",
    "cancel.md",
    "time-limit.md",
    "task.json",
    "history.jsonl",
    "ratings.jsonl",
];
/// Binary-written files of a review round.
const ROUND_FILES: [&str; 5] = [
    "checklists.md",
    "change.diff",
    "drift.md",
    "spec-before.md",
    "verification-before.md",
];

/// A leftover `.tmp-<pid>-<random>` of an atomic write.
pub(super) fn is_temporary(path: &str) -> bool {
    path.rsplit('/')
        .next()
        .and_then(|name| name.strip_prefix(".tmp-")?.split_once('-'))
        .is_some_and(|(process, random)| positive(process).is_some() && !random.is_empty())
}

/// What `revise` moves into `revisions/<n>/`, and the note it writes there.
fn is_moved(path: &str) -> bool {
    matches!(path, "needs-human.md" | "handover.md" | "revise-note.md")
        || Artifact::from_path(path).is_some()
        || is_round_file(path)
        || is_temporary(path)
}

/// `path` without the number that a resumed revision adds to what would be written over: the
/// reverse of `free_name` of the actions, which counts from 2.
fn unnumbered(path: &str) -> Option<String> {
    let (first, rest) = match path.split_once('/') {
        Some((folder, rest)) if folder != "returns" => (folder, Some(rest)),
        _ => (path, None),
    };
    let (stem, extension) = first
        .strip_suffix(".md")
        .map_or((first, ""), |stem| (stem, ".md"));
    let (stem, number) = stem.rsplit_once('-')?;
    positive(number).filter(|number| *number > 1)?;
    let rest = rest.map_or_else(String::new, |rest| format!("/{rest}"));
    Some(format!("{stem}{extension}{rest}"))
}

fn is_round_file(path: &str) -> bool {
    round_file(path)
        .is_some_and(|(_, file)| ROUND_FILES.contains(&file) || file.starts_with("evidence/"))
}

fn is_known(path: &str) -> bool {
    // A revision holds the documents it moved, under their own names, and its note.
    let in_revision = path
        .strip_prefix("revisions/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(number, rest)| {
            positive(number).is_some()
                && (is_moved(rest) || unnumbered(rest).is_some_and(|name| is_moved(&name)))
        });
    is_round_file(path)
        || in_revision
        || path.starts_with("notes/")
        || OTHER_FILES.contains(&path)
        || Artifact::from_path(path).is_some()
        || is_temporary(path)
}

/// Whether only the binary writes the file at `path`, relative to the task folder with `/`
/// separators (PRD-03 section 10.2). The guard and the audit read the same lists.
pub fn is_binary_written(path: &str) -> bool {
    OTHER_FILES.contains(&path)
        || is_round_file(path)
        || is_temporary(path)
        || path == "revisions"
        || path.starts_with("revisions/")
        || matches!(Artifact::from_path(path), Some(Artifact::Acceptance { .. }))
        || matches!(
            Artifact::from_path(path),
            Some(Artifact::Review { checklist, .. }) if checklist == "human"
        )
}

/// The files of a task folder that are not artifacts. Only the Done audit judges them.
pub fn unknown_files(files: &[&str], moment: Moment<'_>) -> Vec<Violation> {
    let audit = matches!(moment, Moment::Audit);
    files
        .iter()
        .filter(|_| audit)
        .filter(|path| !is_known(path))
        .map(|path| {
            let mut violation = Violation::new(key::UNKNOWN_FILE, path);
            violation.values.push(("path", (*path).to_owned()));
            violation
        })
        .collect()
}

/// The violation of a duration that is not `<n>m` or `<n>h`.
pub fn time_limit(value: &str) -> Option<Violation> {
    let lawful = value
        .strip_suffix(['m', 'h'])
        .is_some_and(|number| positive(number).is_some());
    (!lawful).then(|| {
        let mut violation = Violation::new(key::TIME_LIMIT_INVALID, "time-limit.md");
        violation.values.push(("value", value.to_owned()));
        violation
    })
}

#[cfg(test)]
mod tests {
    use super::{Moment, time_limit, unknown_files};

    // req: FR-ART-002
    #[test]
    fn leaves_temporary_files_and_reports_the_claim() {
        let files = [".tmp-1-ab", "review/round-1/.tmp-2-cd", "claim.json"];
        let found: Vec<String> = unknown_files(&files, Moment::Audit)
            .into_iter()
            .map(|v| v.file)
            .collect();
        assert_eq!(found, ["claim.json"]);
    }

    // req: FR-ART-002
    #[test]
    fn knows_only_the_listed_files() {
        let strangers = [
            "mr.md",
            "mr-body.md",
            "review/round-1/notes.txt",
            "review/change.diff",
            "revisions/x/spec.md",
            "revisions/1/mr.md",
            "revisions/1/revisions/1/spec.md",
            ".tmp-a-b",
            ".tmp-1-",
            "returns/other.md",
        ];
        assert_eq!(
            unknown_files(&strangers, Moment::Audit).len(),
            strangers.len()
        );
    }

    // req: FR-ART-002
    #[test]
    fn knows_the_handover_returns_and_board_files() {
        let files = [
            "handover.md",
            "returns/spec-2.md",
            "task.json",
            "history.jsonl",
            "ratings.jsonl",
            ".tmp-1-ab",
        ];
        assert_eq!(unknown_files(&files, Moment::Audit), []);
    }

    #[test]
    fn knows_the_numbered_names_that_a_resumed_revision_leaves() {
        let files = [
            "revisions/1/spec-2.md",
            "revisions/1/needs-human-3.md",
            "revisions/1/review-2/round-1/review-code.md",
            "revisions/1/review-2/round-1/change.diff",
            "revisions/1/returns/spec-1-2.md",
        ];
        assert_eq!(unknown_files(&files, Moment::Audit), []);
        let strangers = [
            "spec-2.md",
            "revisions/1/mr-2.md",
            "revisions/1/spec-1.md",
            "revisions/1/review-x/round-1/change.diff",
        ];
        assert_eq!(
            unknown_files(&strangers, Moment::Audit).len(),
            strangers.len()
        );
    }

    #[test]
    fn accepts_minutes_and_hours_only() {
        for value in ["1m", "90m", "2h"] {
            assert_eq!(time_limit(value), None, "{value}");
        }
        for value in ["", "m", "0m", "1s", "1.5h", "h1", "1 h", "-1m"] {
            assert!(time_limit(value).is_some(), "{value}");
        }
    }

    // req: FR-ART-019 AC 3
    #[test]
    fn reports_unknown_files_at_the_done_audit_alone() {
        let files = ["claim.json"];
        assert_eq!(unknown_files(&files, Moment::Audit).len(), 1);
        assert_eq!(unknown_files(&files, Moment::Stage), []);
    }
}
