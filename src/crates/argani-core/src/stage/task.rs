//! The task as the rules see it: which artifacts pass the checker and what the files of each review
//! round amount to.

use std::collections::{BTreeMap, BTreeSet};

use crate::checker::reading::{self, Visit};
use crate::checker::{
    Approval, Artifact, Context, DEFAULT_CRITERIA_LIMIT, Environment, EvidenceFile, HumanAnswer,
    Method, Moment, Source, Violation, check, collapsed, round_file,
};
use crate::home::{Project, TaskSnapshot};

use super::{Finding, HUMAN_ACTION, TaskProblem};

pub(super) type Files = BTreeMap<String, Option<Vec<u8>>>;

/// What the files of one round amount to.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Outcome {
    Incomplete,
    /// A checklist with `CHANGES` or a criterion with `FAIL`.
    Problems,
    /// The criteria that the human has yet to act on.
    Waiting(Vec<u32>),
    Clean,
}

/// The verdict of the review file of `checklist` in `round`, only when the file passes.
pub(crate) fn review_verdict(
    files: &Files,
    project: &Project,
    round: u32,
    checklist: &str,
) -> Option<&'static str> {
    let task = Task::new(files, project);
    let artifact = Artifact::Review {
        round,
        checklist: checklist.to_owned(),
    };
    task.passes(&artifact)
        .then(|| reading::review_verdict(task.text(&artifact.path())))
        .flatten()
}

pub(super) struct Task<'a> {
    files: &'a Files,
    pub(super) names: Vec<&'a str>,
    criteria_limit: u32,
    human_reasons: Vec<&'a str>,
    pub(super) visits: Vec<Visit>,
    /// The rounds that have a file.
    rounds: BTreeSet<u32>,
}

/// A file that cannot be read. The files that only the binary writes are also unreadable when they
/// are not text, and `checklists.md` when it has another form.
pub(super) fn unreadable(files: &Files) -> Option<&str> {
    files.iter().find_map(|(name, content)| {
        let round = round_file(name);
        let broken = match content {
            None => true,
            Some(content) => {
                let text = std::str::from_utf8(content);
                match round {
                    Some((round, "checklists.md")) => {
                        !text.is_ok_and(|text| reading::checklists(text, round).is_some())
                    }
                    _ => matches!(name.as_str(), "needs-human.md" | "handover.md") && text.is_err(),
                }
            }
        };
        broken.then_some(name.as_str())
    })
}

impl<'a> Task<'a> {
    pub(super) fn new(files: &'a Files, project: &'a Project) -> Self {
        let criteria_limit = project.criteria_limit().unwrap_or(DEFAULT_CRITERIA_LIMIT);
        let human_reasons = project.human_reasons();
        let names: Vec<&str> = files.keys().map(String::as_str).collect();
        let rounds = names
            .iter()
            .filter_map(|name| Some(round_file(name)?.0))
            .collect();
        let mut task = Self {
            files,
            names,
            criteria_limit,
            human_reasons,
            visits: Vec::new(),
            rounds,
        };
        task.visits = reading::visits(task.text("needs-human.md"));
        task
    }

    pub(super) fn has(&self, name: &str) -> bool {
        self.files.contains_key(name)
    }

    fn bytes(&self, name: &str) -> Option<&'a [u8]> {
        self.files.get(name)?.as_deref()
    }

    fn optional_text(&self, name: &str) -> Option<&'a str> {
        std::str::from_utf8(self.bytes(name)?).ok()
    }

    /// The content of a file, empty when it is missing or not text.
    pub(super) fn text(&self, name: &str) -> &'a str {
        self.optional_text(name).unwrap_or_default()
    }

    /// Why the task has no stage although every file can be read.
    pub(super) fn broken(&self) -> Option<TaskProblem> {
        if !self.has("request.md") {
            return Some(TaskProblem::RequestMissing);
        }
        self.stopped_revision()
            .or_else(|| self.invalid_round())
            .or_else(|| self.broken_entry())
    }

    /// An open entry that does not say why the task waits, or what the human is asked.
    fn broken_entry(&self) -> Option<TaskProblem> {
        let asks = |block: &String| {
            let first = block.lines().next().unwrap_or_default();
            let text = first.split_once(':').map_or("", |(_, text)| text);
            !text.trim().is_empty()
        };
        self.visits
            .iter()
            .any(|visit| {
                !visit.answered && (visit.reason.is_empty() || !visit.questions.iter().any(asks))
            })
            .then(|| TaskProblem::Unreadable(Some("needs-human.md".to_owned())))
    }

    fn stopped_revision(&self) -> Option<TaskProblem> {
        let number = self
            .names
            .iter()
            .filter_map(|name| {
                let (number, _) = name.strip_prefix("revisions/")?.split_once('/')?;
                number.parse::<u32>().ok().filter(|number| *number > 0)
            })
            .max()?;
        let finished = self.has(&format!("revisions/{number}/revise-note.md"));
        (!finished).then_some(TaskProblem::RevisionStopped { number })
    }

    fn invalid_round(&self) -> Option<TaskProblem> {
        let invalid = |folder: String| Some(TaskProblem::InvalidRound { folder });
        let unnumbered = self.names.iter().find_map(|name| {
            let (folder, _) = name.strip_prefix("review/round-")?.split_once('/')?;
            round_file(name)
                .is_none()
                .then(|| format!("review/round-{folder}"))
        });
        if let Some(folder) = unnumbered {
            return invalid(folder);
        }
        // Rounds count from 1 without a gap, and only these can be made.
        let wrong = (1..).zip(&self.rounds).find(|(expected, round)| {
            let second = **round == 2 && self.has("review/round-1/spec-check.md");
            expected != *round
                || !(**round == 1 || second || self.by_human(**round) || self.drift(**round))
        });
        wrong.and_then(|(_, round)| invalid(format!("review/round-{round}")))
    }

    /// The largest round, 0 before the first one.
    pub(super) fn last_round(&self) -> u32 {
        self.rounds.last().copied().unwrap_or(0)
    }

    pub(super) fn by_human(&self, round: u32) -> bool {
        self.has(&format!("review/round-{round}/review-human.md"))
    }

    pub(super) fn drift(&self, round: u32) -> bool {
        self.has(&format!("review/round-{round}/drift.md"))
    }

    /// Whether `artifact` breaks no rule that is checked while the stage is derived.
    pub(super) fn passes(&self, artifact: &Artifact) -> bool {
        self.violations(artifact, Moment::Stage).is_empty()
    }

    /// The rules that `artifact` breaks at `moment`, with what the round of it has.
    pub(super) fn violations(&self, artifact: &Artifact, moment: Moment<'_>) -> Vec<Violation> {
        let source = self
            .bytes(&artifact.path())
            .map_or(Source::Missing, Source::Bytes);
        let round = match artifact {
            Artifact::Acceptance { round } | Artifact::SpecCheck { round } => Some(*round),
            _ => None,
        };
        let folder = round.map(|round| format!("review/round-{round}/"));
        let folder = folder.as_deref();
        let copy = |name| self.optional_text(&format!("{}{name}", folder?));
        let evidence: Vec<EvidenceFile<'_>> = self
            .files
            .iter()
            .filter_map(|(name, content)| {
                let path = name.strip_prefix(folder?)?;
                let content = content.as_deref();
                path.starts_with("evidence/").then_some(EvidenceFile {
                    path,
                    size: content.unwrap_or_default().len() as u64,
                    content,
                })
            })
            .collect();
        let answers: Vec<HumanAnswer<'_>> = self
            .visits
            .iter()
            .filter(|visit| visit.reason == HUMAN_ACTION && visit.round == round)
            .flat_map(|visit| {
                visit.results.iter().map(|(criterion, passed)| HumanAnswer {
                    visit: visit.number,
                    criterion: *criterion,
                    passed: *passed,
                    note: &visit.note,
                })
            })
            .collect();
        let context = Context {
            intent: self.text("intent.md"),
            spec: self.text("spec.md"),
            verification: self.text("verification.md"),
            spec_before: copy("spec-before.md"),
            verification_before: copy("verification-before.md"),
            task_files: &self.names,
            criteria_limit: self.criteria_limit,
            human_reasons: &self.human_reasons,
            evidence: &evidence,
            answers: &answers,
        };
        check(artifact, source, &context, moment)
    }

    /// Whether `intent.md` or `spec.md` is not approved yet.
    pub(super) fn draft(&self, name: &str) -> bool {
        reading::status(self.text(name)) == Some(Approval::Draft)
    }

    /// Whether an entry of `source` holds `question`; for a round, only an entry of that round.
    pub(super) fn recorded(
        &self,
        source: &str,
        question: &str,
        round: Option<u32>,
        answered: bool,
    ) -> bool {
        let question = collapsed(question);
        self.visits.iter().any(|visit| {
            visit.source == source
                && (round.is_none() || visit.round == round)
                && (!answered || visit.answered)
                && visit
                    .questions
                    .iter()
                    .any(|recorded| collapsed(recorded) == question)
        })
    }

    /// Whether the document asks a question that has its answer.
    pub(super) fn answered(&self, name: &str) -> bool {
        reading::questions(self.text(name))
            .iter()
            .any(|question| self.recorded(name, question, None, true))
    }

    /// The largest number of a return file of `gate` that passes, 0 when there is none.
    pub(super) fn last_return(&self, gate: crate::checker::Gate) -> u32 {
        self.names
            .iter()
            .filter_map(|name| crate::checker::return_file(name))
            .filter(|(found, number)| {
                *found == gate
                    && self.passes(&Artifact::Return {
                        gate,
                        number: *number,
                    })
            })
            .map(|(_, number)| number)
            .max()
            .unwrap_or(0)
    }

    /// The review files of `round` that the checklists have.
    fn reviews(&self, round: u32) -> impl Iterator<Item = &'a str> {
        let folder = format!("review/round-{round}/review-");
        self.names.iter().copied().filter(move |name| {
            name.strip_prefix(&folder)
                .and_then(|rest| rest.strip_suffix(".md"))
                .is_some_and(|checklist| checklist != "human")
        })
    }

    fn changes(&self, name: &str) -> bool {
        reading::review_verdict(self.text(name)) == Some("CHANGES")
    }

    pub(super) fn results(&self, round: u32) -> BTreeMap<u32, bool> {
        reading::results(self.text(&format!("review/round-{round}/acceptance.md")))
    }

    pub(super) fn outcome(&self, round: u32) -> Outcome {
        let folder = format!("review/round-{round}");
        let listed = self.optional_text(&format!("{folder}/checklists.md"));
        let Some(checklists) = listed.and_then(|listed| reading::checklists(listed, round)) else {
            return Outcome::Incomplete;
        };
        let reviewed = checklists.iter().all(|checklist| {
            self.passes(&Artifact::Review {
                round,
                checklist: (*checklist).to_owned(),
            })
        });
        if !self.has(&format!("{folder}/change.diff"))
            || !reviewed
            || !self.passes(&Artifact::Acceptance { round })
        {
            return Outcome::Incomplete;
        }
        let results = self.results(round);
        let changes = checklists
            .iter()
            .any(|checklist| self.changes(&format!("{folder}/review-{checklist}.md")));
        if changes || results.values().any(|passed| !passed) {
            return Outcome::Problems;
        }
        let waiting: Vec<u32> = reading::methods(self.text("verification.md"))
            .into_iter()
            .filter(|(criterion, method)| {
                *method == Method::HumanAction && !results.contains_key(criterion)
            })
            .map(|(criterion, _)| criterion)
            .collect();
        if waiting.is_empty() {
            Outcome::Clean
        } else {
            Outcome::Waiting(waiting)
        }
    }

    pub(super) fn needs_rework(&self, round: u32) -> bool {
        self.by_human(round)
            || round == 1
                && (self.has("review/round-1/spec-before.md")
                    || self.outcome(1) == Outcome::Problems)
    }

    fn spec_checked(&self, round: u32) -> bool {
        self.passes(&Artifact::SpecCheck { round })
    }

    pub(super) fn spec_check_running(&self, round: u32) -> bool {
        self.needs_rework(round) && !self.spec_checked(round)
    }

    pub(super) fn build_ready(&self) -> bool {
        self.passes(&Artifact::Plan)
            && self.passes(&Artifact::Build)
            && reading::questions(self.text("build.md")).is_empty()
    }

    fn rework_section(&self, round: u32) -> bool {
        reading::reworked(self.text("build.md"), round)
    }

    pub(super) fn rework_done(&self, round: u32) -> bool {
        self.spec_checked(round) && self.build_ready() && self.rework_section(round)
    }

    /// The findings of the rounds before `round` that no spec check and rework has taken in.
    pub(super) fn outstanding(&self, round: u32) -> Vec<Finding> {
        let mut found = Vec::new();
        let handled =
            (1..round).rfind(|later| self.spec_checked(*later) && self.rework_section(*later));
        let handled_from = |first: u32| handled.is_some_and(|later| later >= first);
        for earlier in 1..round {
            let by_human = self.by_human(earlier);
            // A human round is reviewed after its own rework.
            if !handled_from(earlier + u32::from(by_human)) {
                found.extend(
                    self.reviews(earlier)
                        .filter(|name| self.changes(name))
                        .map(|name| Finding::Review {
                            round: earlier,
                            file: name.to_owned(),
                            items: reading::findings(self.text(name)),
                        }),
                );
                found.extend(
                    self.results(earlier)
                        .into_iter()
                        .filter(|(_, passed)| !passed)
                        .map(|(criterion, _)| Finding::Criterion {
                            round: earlier,
                            criterion,
                        }),
                );
            }
            if by_human && !handled_from(earlier) {
                found.push(Finding::HumanNote { round: earlier });
            }
        }
        found
    }
}

/// The rules that the artifact at `path` breaks when its writer checks it (FR-ART-019); `None`
/// when no artifact has that name.
pub fn check_artifact(
    snapshot: &TaskSnapshot,
    project: &Project,
    path: &str,
    environment: &Environment<'_>,
) -> Option<Vec<Violation>> {
    let artifact = Artifact::from_path(path)?;
    let task = Task::new(&snapshot.files, project);
    Some(task.violations(&artifact, Moment::Write(environment)))
}
