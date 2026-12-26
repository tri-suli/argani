//! The stage of a task, derived from the files of its folder and the project configuration by the
//! ordered rules of FR-ART-018. It reads no file, clock, or environment and writes nothing, so the
//! same input always gives the same stage.

mod audit;
mod problem;
mod reviews;
mod rules;
mod task;
#[cfg(test)]
mod documents {
    mod tests;
}
#[cfg(test)]
mod errors {
    mod tests;
}
#[cfg(test)]
mod findings {
    mod tests;
}
#[cfg(test)]
mod rounds {
    mod tests;
}
#[cfg(test)]
pub(crate) mod tests;
#[cfg(test)]
mod waiting {
    mod tests;
}

pub use audit::audit;
pub use problem::TaskProblem;
pub(crate) use problem::{cause_action, label};
pub(crate) use reviews::rounds;
pub use rules::derive;
pub use task::check_artifact;
pub(crate) use task::review_verdict;

use crate::checker::Gate;

/// The stage of a task with what the caller of that stage needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Stage {
    Error(TaskProblem),
    Cancelled,
    Done,
    NeedsHuman(Waiting),
    NeedsIntake,
    NeedsIntentFix {
        number: u32,
    },
    NeedsIntentApproval,
    NeedsSpecCheck {
        round: u32,
        /// The findings of earlier rounds that no rework has handled.
        outstanding: Vec<Finding>,
    },
    NeedsSpec,
    NeedsSpecFix {
        number: u32,
    },
    NeedsSpecApproval,
    NeedsBuild,
    NeedsRework {
        round: u32,
    },
    /// The round to review; it is opened first when it has no file yet.
    NeedsReview {
        round: u32,
    },
    NeedsDecision {
        round: u32,
    },
    NeedsHandover {
        round: u32,
    },
}

/// A column of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Intake,
    Spec,
    Build,
    Review,
    Approve,
    NeedsHuman,
    Done,
}

impl Column {
    /// The name as `board.json` writes it.
    pub fn name(self) -> &'static str {
        match self {
            Self::Intake => "Intake",
            Self::Spec => "Spec",
            Self::Build => "Build",
            Self::Review => "Review",
            Self::Approve => "Approve",
            Self::NeedsHuman => "Needs human",
            Self::Done => "Done",
        }
    }
}

impl Stage {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Error(_) => "error",
            Self::Cancelled => "cancelled",
            Self::Done => "done",
            Self::NeedsHuman(_) => "needs-human",
            Self::NeedsIntake => "needs-intake",
            Self::NeedsIntentFix { .. } => "needs-intent-fix",
            Self::NeedsIntentApproval => "needs-intent-approval",
            Self::NeedsSpecCheck { .. } => "needs-spec-check",
            Self::NeedsSpec => "needs-spec",
            Self::NeedsSpecFix { .. } => "needs-spec-fix",
            Self::NeedsSpecApproval => "needs-spec-approval",
            Self::NeedsBuild => "needs-build",
            Self::NeedsRework { .. } => "needs-rework",
            Self::NeedsReview { .. } => "needs-review",
            Self::NeedsDecision { .. } => "needs-decision",
            Self::NeedsHandover { .. } => "needs-handover",
        }
    }

    /// A cancelled task is in the Done column; its stage is the cancel marker.
    pub fn column(&self) -> Column {
        match self {
            Self::Error(_) | Self::NeedsHuman(_) => Column::NeedsHuman,
            Self::Cancelled | Self::Done => Column::Done,
            Self::NeedsIntake | Self::NeedsIntentFix { .. } | Self::NeedsIntentApproval => {
                Column::Intake
            }
            Self::NeedsSpec | Self::NeedsSpecFix { .. } | Self::NeedsSpecApproval => Column::Spec,
            Self::NeedsSpecCheck { .. } | Self::NeedsBuild | Self::NeedsRework { .. } => {
                Column::Build
            }
            Self::NeedsReview { .. } => Column::Review,
            Self::NeedsDecision { .. } | Self::NeedsHandover { .. } => Column::Approve,
        }
    }

    /// The reason name of a task that waits for a human.
    pub fn reason(&self) -> Option<&str> {
        match self {
            Self::Error(_) => Some("task-unreadable"),
            Self::NeedsHuman(Waiting::Open { reason, .. }) => Some(reason),
            Self::NeedsHuman(Waiting::Missing(condition)) => Some(condition.reason()),
            _ => None,
        }
    }
}

/// Why a task waits for a human.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// `needs-human.md` has an entry without an answer.
    Open {
        visit: u32,
        reason: String,
        /// The pending stage.
        stage: String,
        round: Option<u32>,
    },
    /// A condition has no entry yet; the sync action writes it.
    Missing(Condition),
}

/// A condition N-1 to N-4 or N-6. N-5 is recorded by an action and never derived.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Condition {
    /// N-1: questions of an artifact that no entry holds yet.
    Questions {
        source: &'static str,
        /// Only for `build.md` and `decision.md`.
        round: Option<u32>,
        questions: Vec<String>,
    },
    /// N-2: a complete round after round 1 with findings.
    RoundProblems { round: u32, drift: bool },
    /// N-3: a drift round right after a drift round.
    RepeatedDrift { round: u32 },
    /// N-4: the criteria that need an action of the human.
    HumanAction { round: u32, criteria: Vec<u32> },
    /// N-6: a gate returned its document for the third time or later.
    ReturnsUsedUp { gate: Gate, number: u32 },
}

const ROUNDS_USED_UP: &str = "review-rounds-used-up";
const CHANGE_OUTSIDE_TASK: &str = "change-outside-task";
const REPEATED_CHANGE: &str = "repeated-change-outside-task";
const HUMAN_ACTION: &str = "human-action-needed";

impl Condition {
    /// The `Reason:` of the entry.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Questions { .. } => "agent-question",
            Self::RoundProblems { drift: false, .. } => ROUNDS_USED_UP,
            Self::RoundProblems { drift: true, .. } => CHANGE_OUTSIDE_TASK,
            Self::RepeatedDrift { .. } => REPEATED_CHANGE,
            Self::HumanAction { .. } => HUMAN_ACTION,
            Self::ReturnsUsedUp { .. } => "returns-used-up",
        }
    }

    /// The `Round:` of the entry.
    pub fn round(&self) -> Option<u32> {
        match self {
            Self::Questions { round, .. } => *round,
            Self::RoundProblems { round, .. }
            | Self::RepeatedDrift { round }
            | Self::HumanAction { round, .. } => Some(*round),
            Self::ReturnsUsedUp { .. } => None,
        }
    }

    /// The `Source:` of the entry.
    pub fn source(&self) -> String {
        match self {
            Self::Questions { source, .. } => (*source).to_owned(),
            Self::RoundProblems { .. } | Self::RepeatedDrift { .. } => "argani".to_owned(),
            Self::HumanAction { .. } => "verification.md".to_owned(),
            Self::ReturnsUsedUp { gate, number } => crate::checker::Artifact::Return {
                gate: *gate,
                number: *number,
            }
            .path(),
        }
    }

    /// The `Stage:` of the entry: the stage that waits for the answer.
    pub fn pending_stage(&self) -> &'static str {
        match self {
            Self::Questions { source, round, .. } => match *source {
                "intent.md" => "needs-intake",
                "spec.md" => "needs-spec",
                "decision.md" => "needs-decision",
                _ if *round == Some(0) => "needs-build",
                _ => "needs-rework",
            },
            Self::ReturnsUsedUp {
                gate: Gate::Intent, ..
            } => "needs-intent-fix",
            Self::ReturnsUsedUp {
                gate: Gate::Spec, ..
            } => "needs-spec-fix",
            _ => "needs-review",
        }
    }
}

/// A finding of an earlier round, which a spec check has to take in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Finding {
    /// A review file with verdict `CHANGES`, and its findings.
    Review {
        round: u32,
        file: String,
        items: Vec<String>,
    },
    /// An `AC-n` with `Result: FAIL` in `acceptance.md`.
    Criterion { round: u32, criterion: u32 },
    /// The note of `review-human.md`.
    HumanNote { round: u32 },
}
