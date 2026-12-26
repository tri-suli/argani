//! The artifacts the checker knows, derived from their place in the task folder.

/// Gate whose return file is checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    Intent,
    Spec,
}

impl Gate {
    pub(super) fn name(self) -> &'static str {
        match self {
            Gate::Intent => "intent",
            Gate::Spec => "spec",
        }
    }
}

/// An artifact of a task, identified by its path inside the task folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Artifact {
    Intent,
    Spec,
    Verification,
    Plan,
    Build,
    Decision,
    Review { round: u32, checklist: String },
    Acceptance { round: u32 },
    SpecCheck { round: u32 },
    Return { gate: Gate, number: u32 },
}

/// A number written as the files of a task name it: digits only, from 1.
pub(super) fn positive(text: &str) -> Option<u32> {
    let digits = !text.starts_with('0') && text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

/// The round folder and the file below it of a `review/round-<N>/...` path.
pub(crate) fn round_file(path: &str) -> Option<(u32, &str)> {
    let (round, file) = path.strip_prefix("review/round-")?.split_once('/')?;
    Some((positive(round)?, file))
}

/// The gate and number of a `returns/<gate>-<n>.md` path.
pub(crate) fn return_file(path: &str) -> Option<(Gate, u32)> {
    let (gate, number) = path
        .strip_prefix("returns/")?
        .strip_suffix(".md")?
        .split_once('-')?;
    let gate = [Gate::Intent, Gate::Spec]
        .into_iter()
        .find(|candidate| candidate.name() == gate)?;
    Some((gate, positive(number)?))
}

impl Artifact {
    /// The artifact at `path`, relative to the task folder with `/` separators.
    pub fn from_path(path: &str) -> Option<Self> {
        let fixed = [
            Self::Intent,
            Self::Spec,
            Self::Verification,
            Self::Plan,
            Self::Build,
            Self::Decision,
        ];
        if let Some(found) = fixed.into_iter().find(|artifact| artifact.path() == path) {
            return Some(found);
        }
        if let Some((gate, number)) = return_file(path) {
            return Some(Self::Return { gate, number });
        }
        let (round, file) = round_file(path)?;
        match file {
            "acceptance.md" => Some(Self::Acceptance { round }),
            "spec-check.md" => Some(Self::SpecCheck { round }),
            _ => {
                let checklist = file.strip_prefix("review-")?.strip_suffix(".md")?;
                (!checklist.is_empty() && !checklist.contains('/')).then(|| Self::Review {
                    round,
                    checklist: checklist.to_owned(),
                })
            }
        }
    }

    /// The path inside the task folder.
    pub fn path(&self) -> String {
        match self {
            Self::Intent => "intent.md".to_owned(),
            Self::Spec => "spec.md".to_owned(),
            Self::Verification => "verification.md".to_owned(),
            Self::Plan => "plan.md".to_owned(),
            Self::Build => "build.md".to_owned(),
            Self::Decision => "decision.md".to_owned(),
            Self::Review { round, checklist } => {
                format!("review/round-{round}/review-{checklist}.md")
            }
            Self::Acceptance { round } => format!("review/round-{round}/acceptance.md"),
            Self::SpecCheck { round } => format!("review/round-{round}/spec-check.md"),
            Self::Return { gate, number } => format!("returns/{}-{number}.md", gate.name()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Artifact, Gate};

    #[test]
    fn derives_the_artifact_from_its_path_and_back() {
        for artifact in [
            Artifact::Intent,
            Artifact::Spec,
            Artifact::Verification,
            Artifact::Plan,
            Artifact::Build,
            Artifact::Decision,
            Artifact::Acceptance { round: 2 },
            Artifact::SpecCheck { round: 12 },
            Artifact::Review {
                round: 1,
                checklist: "ui-design".to_owned(),
            },
            Artifact::Return {
                gate: Gate::Spec,
                number: 3,
            },
        ] {
            assert_eq!(Artifact::from_path(&artifact.path()), Some(artifact));
        }
    }

    #[test]
    fn knows_no_other_path() {
        for path in [
            "request.md",
            "notes/intent.md",
            "returns/plan-1.md",
            "returns/intent-0.md",
            "returns/intent-99999999999.md",
            "review/round-01/acceptance.md",
            "review/round-x/acceptance.md",
            "review/round-1/review-.md",
            "review/round-1/review-a/b.md",
            "review/round-1/drift.md",
            "review/round-1",
            "review/round-1/review-code.txt",
            "returns/intent-1",
        ] {
            assert_eq!(Artifact::from_path(path), None, "{path}");
        }
    }
}
