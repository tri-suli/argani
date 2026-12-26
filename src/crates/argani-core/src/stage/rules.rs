//! The ordered rules of FR-ART-018; the first that matches decides.

use crate::checker::reading;
use crate::checker::{Artifact, Gate};
use crate::home::{Project, TaskSnapshot};

use super::task::{Outcome, Task, unreadable};
use super::{
    CHANGE_OUTSIDE_TASK, Condition, HUMAN_ACTION, REPEATED_CHANGE, ROUNDS_USED_UP, Stage,
    TaskProblem, Waiting,
};

/// The stage of the task in `snapshot`, under the configuration of its project. `None` stands for
/// a task folder or a configuration that cannot be read.
pub fn derive(snapshot: Option<&TaskSnapshot>, project: Option<&Project>) -> Stage {
    let Some(project) = project else {
        return Stage::Error(TaskProblem::ConfigUnreadable);
    };
    let Some(snapshot) = snapshot else {
        return Stage::Error(TaskProblem::Unreadable(None));
    };
    if let Some(name) = unreadable(&snapshot.files) {
        return Stage::Error(TaskProblem::Unreadable(Some(name.to_owned())));
    }
    if snapshot.files.contains_key("cancel.md") {
        return Stage::Cancelled;
    }
    let task = Task::new(&snapshot.files, project);
    match task.broken() {
        Some(problem) => Stage::Error(problem),
        None => flow(&task),
    }
}

/// The verdict of `decision.md` when it decides the last round.
fn decision(task: &Task<'_>) -> Option<&'static str> {
    let content = task.text("decision.md");
    let current =
        task.passes(&Artifact::Decision) && reading::round(content) == Some(task.last_round());
    current
        .then(|| reading::decision_verdict(content))
        .flatten()
}

/// Rules 4 to 16.
fn flow(task: &Task<'_>) -> Stage {
    let round = task.last_round();
    let decision = decision(task);
    let approved = decision == Some("APPROVE");
    if approved && reading::handover_round(task.text("handover.md")) == Some(round) {
        return Stage::Done;
    }
    if let Some(waiting) = waiting(task, decision) {
        return Stage::NeedsHuman(waiting);
    }
    if let Some(stage) = intake(task) {
        return stage;
    }
    if task.spec_check_running(round) {
        return Stage::NeedsSpecCheck {
            round,
            outstanding: task.outstanding(round),
        };
    }
    if let Some(stage) = specification(task) {
        return stage;
    }
    if round == 0 {
        return if task.build_ready() {
            Stage::NeedsReview { round: 1 }
        } else {
            Stage::NeedsBuild
        };
    }
    if task.needs_rework(round) {
        if !task.rework_done(round) {
            return Stage::NeedsRework { round };
        }
        if round == 1 {
            return Stage::NeedsReview { round: 2 };
        }
    }
    let outcome = task.outcome(round);
    if outcome == Outcome::Incomplete {
        return Stage::NeedsReview { round };
    }
    let escalation_answered = decision == Some("ESCALATE")
        && reading::questions(task.text("decision.md"))
            .iter()
            .all(|question| task.recorded("decision.md", question, Some(round), true));
    if outcome == Outcome::Clean && decision.is_none() || escalation_answered {
        return Stage::NeedsDecision { round };
    }
    if approved {
        return Stage::NeedsHandover { round };
    }
    Stage::Error(TaskProblem::UnknownLayout)
}

/// Rules 6, 6a, and 7.
fn intake(task: &Task<'_>) -> Option<Stage> {
    let draft = task.draft("intent.md");
    if !task.passes(&Artifact::Intent) || draft && task.answered("intent.md") {
        return Some(Stage::NeedsIntake);
    }
    if let Some(number) = allowed_return(task, Gate::Intent) {
        return Some(Stage::NeedsIntentFix { number });
    }
    draft.then_some(Stage::NeedsIntentApproval)
}

/// Rules 9, 9a, and 10.
fn specification(task: &Task<'_>) -> Option<Stage> {
    let draft = task.draft("spec.md");
    if !task.passes(&Artifact::Spec)
        || !task.passes(&Artifact::Verification)
        || draft && task.answered("spec.md")
    {
        return Some(Stage::NeedsSpec);
    }
    if let Some(number) = allowed_return(task, Gate::Spec) {
        return Some(Stage::NeedsSpecFix { number });
    }
    draft.then_some(Stage::NeedsSpecApproval)
}

/// The number of the return of `gate` that its document has not answered while the downstream
/// document does not exist.
fn open_return(task: &Task<'_>, gate: Gate) -> Option<u32> {
    let (document, downstream_exists) = match gate {
        Gate::Intent => ("intent.md", task.has("spec.md")),
        Gate::Spec => ("spec.md", task.last_round() > 0 || task.has("plan.md")),
    };
    let number = task.last_return(gate);
    (!downstream_exists && number > reading::return_number(task.text(document))).then_some(number)
}

/// Whether an entry, open or answered, holds the third or a later return.
fn returns_entry(task: &Task<'_>, gate: Gate, number: u32, answered: bool) -> bool {
    let source = Condition::ReturnsUsedUp { gate, number }.source();
    task.visits
        .iter()
        .any(|visit| visit.source == source && (!answered || visit.answered))
}

fn allowed_return(task: &Task<'_>, gate: Gate) -> Option<u32> {
    open_return(task, gate)
        .filter(|number| *number <= 2 || returns_entry(task, gate, *number, true))
}

/// Rule 5: an open entry, or a condition that has no entry yet.
fn waiting(task: &Task<'_>, decision: Option<&str>) -> Option<Waiting> {
    if let Some(visit) = task.visits.iter().find(|visit| !visit.answered) {
        return Some(Waiting::Open {
            visit: visit.number,
            reason: visit.reason.clone(),
            stage: visit.stage.clone(),
            round: visit.round,
        });
    }
    unrecorded_questions(task, decision)
        .or_else(|| round_condition(task))
        .or_else(|| {
            [Gate::Intent, Gate::Spec].into_iter().find_map(|gate| {
                let number = open_return(task, gate).filter(|number| *number > 2)?;
                (!returns_entry(task, gate, number, false))
                    .then_some(Condition::ReturnsUsedUp { gate, number })
            })
        })
        .map(Waiting::Missing)
}

/// A file that may ask questions: its name, the round of its entry, and whether it asks now.
type Asking<'a> = (&'static str, Option<u32>, &'a dyn Fn() -> bool);

/// N-1.
fn unrecorded_questions(task: &Task<'_>, decision: Option<&str>) -> Option<Condition> {
    let round = task.last_round();
    let asking: [Asking<'_>; 4] = [
        ("intent.md", None, &|| {
            task.draft("intent.md") && task.passes(&Artifact::Intent)
        }),
        ("spec.md", None, &|| {
            task.draft("spec.md") && task.passes(&Artifact::Spec) && !task.spec_check_running(round)
        }),
        ("build.md", Some(round), &|| task.passes(&Artifact::Build)),
        ("decision.md", Some(round), &|| decision == Some("ESCALATE")),
    ];
    asking.into_iter().find_map(|(source, round, asks)| {
        if !asks() {
            return None;
        }
        let mut questions = reading::questions(task.text(source));
        questions.retain(|question| !task.recorded(source, question, round, false));
        (!questions.is_empty()).then_some(Condition::Questions {
            source,
            round,
            questions,
        })
    })
}

/// N-2, N-3, and N-4, each asked once for a round.
fn round_condition(task: &Task<'_>) -> Option<Condition> {
    let round = task.last_round();
    if round == 0 {
        return None;
    }
    let entry = |reason| {
        task.visits
            .iter()
            .any(|visit| visit.reason == reason && visit.round == Some(round))
    };
    let outcome = task.outcome(round);
    let drift = task.drift(round);
    let reason = if drift {
        CHANGE_OUTSIDE_TASK
    } else {
        ROUNDS_USED_UP
    };
    if round > 1 && outcome == Outcome::Problems && !entry(reason) {
        return Some(Condition::RoundProblems { round, drift });
    }
    if drift && task.drift(round - 1) && !entry(REPEATED_CHANGE) {
        return Some(Condition::RepeatedDrift { round });
    }
    match outcome {
        Outcome::Waiting(criteria) if !entry(HUMAN_ACTION) => {
            Some(Condition::HumanAction { round, criteria })
        }
        _ => None,
    }
}
