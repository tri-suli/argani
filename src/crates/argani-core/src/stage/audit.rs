//! The audit of a Done task (FR-ART-025): the rules of `Moment::Audit` over everything that made it
//! Done. It only reads.

use argani_messages::key;

use crate::checker::reading;
use crate::checker::{Artifact, Moment, Report, Violation, unknown_files};
use crate::home::{Project, TaskSnapshot};

use super::task::Task;
use super::{Stage, derive};

/// What the task in `snapshot` breaks; `None` for a task that is not Done or is cancelled.
pub fn audit(snapshot: &TaskSnapshot, project: &Project) -> Option<Vec<Violation>> {
    // Done already says that the decision approves the last round and that its handover is noted.
    (derive(Some(snapshot), Some(project)) == Stage::Done).then(|| {
        let mut found = broken_rules(&Task::new(&snapshot.files, project));
        let others: Vec<&str> = snapshot.others.iter().map(String::as_str).collect();
        found.extend(unknown_files(&others, Moment::Audit));
        found
    })
}

fn broken_rules(task: &Task<'_>) -> Vec<Violation> {
    let check = |artifact: &Artifact| task.violations(artifact, Moment::Audit);
    let mut found = Vec::new();
    for artifact in [Artifact::Intent, Artifact::Spec] {
        found.extend(check(&artifact));
        let path = artifact.path();
        if task.draft(&path) {
            let mut report = Report::new(path);
            report.add(key::STATUS_INVALID);
            found.extend(report.found);
        }
    }
    for artifact in [Artifact::Verification, Artifact::Plan, Artifact::Build] {
        found.extend(check(&artifact));
    }
    let round = task.last_round();
    let folder = format!("review/round-{round}");
    let listed = format!("{folder}/checklists.md");
    let checklists = reading::checklists(task.text(&listed), round);
    let change = format!("{folder}/change.diff");
    let missing = [
        (!task.has(&change)).then_some(change),
        checklists.is_none().then_some(listed),
    ];
    for name in missing.into_iter().flatten() {
        let mut report = Report::new(name);
        report.add(key::FILE_MISSING);
        found.extend(report.found);
    }
    for checklist in checklists.unwrap_or_default() {
        let artifact = Artifact::Review {
            round,
            checklist: checklist.to_owned(),
        };
        found.extend(check(&artifact));
        let path = artifact.path();
        if reading::review_verdict(task.text(&path)) == Some("CHANGES") {
            let mut report = Report::new(path);
            report.add(key::VERDICT_INVALID).value("words", "PASS");
            found.extend(report.found);
        }
    }
    let artifact = Artifact::Acceptance { round };
    found.extend(check(&artifact));
    for (criterion, passed) in task.results(round) {
        if !passed {
            let mut report = Report::new(artifact.path());
            report.add(key::ACCEPTANCE_RESULT_INVALID).ac(criterion);
            found.extend(report.found);
        }
    }
    found.extend(unknown_files(&task.names, Moment::Audit));
    found
}

#[cfg(test)]
mod tests;
