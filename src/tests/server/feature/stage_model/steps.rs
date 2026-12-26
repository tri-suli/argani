//! The steps of the model: the table of PRD-14 section 10.4.1.

use std::fmt;

use super::state::{
    Condition, Document, Gate, Handover, RoundKind, RoundResult, Rules, Stage, State, Verdict, bit,
};

/// The most returns per gate that the exploration writes.
pub const RETURN_BOUND: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Step {
    Intake,
    IntakeAsk,
    IntakeFix,
    IntakeFixAsk,
    ApproveIntent,
    SpecWrite,
    SpecAsk,
    ReturnIntent,
    SpecFix,
    SpecFixAsk,
    ApproveSpec,
    ReturnSpec,
    BuildAsk,
    Build,
    ReworkBuild,
    SyncCopy,
    SpecCheckImplementation,
    SpecCheckSpec,
    SpecCheckDropReturn,
    SpecCheckPartial,
    SpecCheckFinish,
    OpenRound,
    OpenRoundCrash,
    ReviewClean,
    ReviewBad,
    ReviewFail,
    ReviewWait,
    Approve,
    Escalate,
    Handover,
    HandoverUncertain,
    Drift,
    DriftCrash,
    SyncEntry,
    Answer(Answer),
    /// A note on a bad round, stopped before the entry is marked answered.
    AnswerNoteCrash,
    /// A note on a bad round, stopped after creating the round folder.
    AnswerNoteFolderCrash,
    HumanRework,
    HumanReworkCrash,
    ReviseIntent,
    ReviseSpec,
}

/// An answer of a human, as PRD-14 section 10.4.1 names them.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Answer {
    Text,
    Note,
    CriterionResults,
    Done,
    Retry,
    Cancel,
}

pub const ANSWERS: [Answer; 6] = [
    Answer::Text,
    Answer::Note,
    Answer::CriterionResults,
    Answer::Done,
    Answer::Retry,
    Answer::Cancel,
];

impl Step {
    pub fn is_human(self) -> bool {
        matches!(
            self,
            Self::Answer(_)
                | Self::AnswerNoteCrash
                | Self::AnswerNoteFolderCrash
                | Self::HumanRework
                | Self::HumanReworkCrash
                | Self::ReviseIntent
                | Self::ReviseSpec
        )
    }

    pub fn is_revise(self) -> bool {
        matches!(self, Self::ReviseIntent | Self::ReviseSpec)
    }
}

impl fmt::Display for Step {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let name = match self {
            Self::Intake => "intake",
            Self::IntakeAsk => "intake-ask",
            Self::IntakeFix => "intake-fix",
            Self::IntakeFixAsk => "intake-fix-ask",
            Self::ApproveIntent => "approve-intent",
            Self::SpecWrite => "spec-write",
            Self::SpecAsk => "spec-ask",
            Self::ReturnIntent => "return-intent",
            Self::SpecFix => "spec-fix",
            Self::SpecFixAsk => "spec-fix-ask",
            Self::ApproveSpec => "approve-spec",
            Self::ReturnSpec => "return-spec",
            Self::BuildAsk => "build-ask",
            Self::Build => "build",
            Self::ReworkBuild => "rework-build",
            Self::SyncCopy => "sync-copy",
            Self::SpecCheckImplementation => "speccheck-impl",
            Self::SpecCheckSpec => "speccheck-spec",
            Self::SpecCheckDropReturn => "speccheck-drop-return",
            Self::SpecCheckPartial => "speccheck-partial",
            Self::SpecCheckFinish => "speccheck-finish",
            Self::OpenRound => "open-round",
            Self::OpenRoundCrash => "open-round-crash",
            Self::ReviewClean => "review-clean",
            Self::ReviewBad => "review-bad",
            Self::ReviewFail => "review-fail",
            Self::ReviewWait => "review-wait",
            Self::Approve => "APPROVE",
            Self::Escalate => "ESCALATE",
            Self::Handover => "handover",
            Self::HandoverUncertain => "handover-uncertain",
            Self::Drift => "drift",
            Self::DriftCrash => "drift-crash",
            Self::SyncEntry => "sync-entry",
            Self::Answer(Answer::Text) => "answer",
            Self::Answer(Answer::Note) => "answer-note",
            Self::Answer(Answer::CriterionResults) => "answer-ac",
            Self::Answer(Answer::Done) => "answer-done",
            Self::Answer(Answer::Retry) => "answer-retry",
            Self::Answer(Answer::Cancel) => "answer-cancel",
            Self::AnswerNoteCrash => "answer-note-crash",
            Self::AnswerNoteFolderCrash => "answer-note-mkdir-crash",
            Self::HumanRework => "H-rework",
            Self::HumanReworkCrash => "H-rework-crash",
            Self::ReviseIntent => "revise-intent",
            Self::ReviseSpec => "revise-spec",
        };
        formatter.write_str(name)
    }
}

/// The state after `answer` on the open entry, or `None` when the entry does not accept that answer
/// (`answer-invalid`, which writes nothing).
pub fn answered(state: &State, answer: Answer) -> Option<State> {
    let entry = state.open_entry()?;
    let mut next = *state;
    next.human_steps_left = next.human_steps_left.checked_sub(1)?;
    next.close_entries();
    match (entry.condition, answer) {
        (_, Answer::Cancel) => next.cancelled = true,
        (
            Condition::IntentQuestion
            | Condition::SpecQuestion
            | Condition::BuildQuestion
            | Condition::DecisionQuestion,
            Answer::Text,
        ) => {}
        (Condition::BadRound, Answer::Note) => {
            // `review-human.md` goes to round `Round:` + 1 of the entry, also when answered again.
            next.keep_rounds(usize::from(entry.number));
            next.open_round(RoundKind::Human);
        }
        (Condition::SecondDrift | Condition::ReturnsUsedUp(_), Answer::Note) => {}
        (Condition::HumanAction, Answer::CriterionResults) => {
            next.change_latest_round(|round| round.result = None);
        }
        (Condition::UncertainHandover, Answer::Done) => next.handover = Handover::Completed,
        (Condition::UncertainHandover, Answer::Retry) => {}
        _ => return None,
    }
    Some(next)
}

/// Every step that changes `state`, with the state it leads to.
pub fn steps(state: &State, rules: Rules) -> Vec<(Step, State)> {
    let mut found = Vec::new();
    let stage = state.stage(rules);
    if matches!(stage, Stage::Cancelled | Stage::Done | Stage::Error) {
        return found;
    }
    let mut add = |step: Step, change: &dyn Fn(&mut State)| {
        let mut next = *state;
        change(&mut next);
        if step.is_human() {
            next.human_steps_left -= 1;
        }
        found.push((step, next));
    };
    agent_steps(state, stage, rules, &mut add);
    if stage == Stage::NeedsHuman {
        entry_steps(state, rules, &mut found);
    }
    human_steps(state, stage, rules, &mut found);
    // A stop that leaves the state unchanged is not a step.
    found.retain(|(_, next)| next != state);
    found
}

/// The steps of agents, of the binary, and of drift.
fn agent_steps(
    state: &State,
    stage: Stage,
    rules: Rules,
    add: &mut impl FnMut(Step, &dyn Fn(&mut State)),
) {
    let round = state.latest_round_number();
    let number = round as u8;
    if matches!(stage, Stage::NeedsBuild | Stage::NeedsRework)
        && !state.build_has_question
        && !state.has_entry(Condition::BuildQuestion, number)
    {
        add(Step::BuildAsk, &|next| next.build_has_question = true);
    }
    match stage {
        Stage::NeedsIntake => {
            add(Step::Intake, &|next| write_intent(next, false));
            if !state.has_entry(Condition::IntentQuestion, 0) {
                add(Step::IntakeAsk, &|next| write_intent(next, true));
            }
        }
        Stage::NeedsIntentFix => {
            add(Step::IntakeFix, &|next| {
                write_intent(next, false);
                next.write_return_line(Gate::Intent);
            });
            if !state.has_entry(Condition::IntentQuestion, 0) {
                add(Step::IntakeFixAsk, &|next| {
                    write_intent(next, true);
                    next.write_return_line(Gate::Intent);
                });
            }
        }
        Stage::NeedsIntentApproval => add(Step::ApproveIntent, &|next| {
            next.intent = Document::Approved;
        }),
        Stage::NeedsSpec => {
            add(Step::SpecWrite, &|next| write_spec(next, false));
            if state.spec == Document::Missing {
                if !state.has_entry(Condition::SpecQuestion, 0) {
                    add(Step::SpecAsk, &|next| write_spec(next, true));
                }
                if state.returns(Gate::Intent) < RETURN_BOUND {
                    add(Step::ReturnIntent, &|next| next.add_return(Gate::Intent));
                }
            }
        }
        Stage::NeedsSpecFix => {
            add(Step::SpecFix, &|next| {
                write_spec(next, false);
                next.write_return_line(Gate::Spec);
            });
            if !state.has_entry(Condition::SpecQuestion, 0) {
                add(Step::SpecFixAsk, &|next| {
                    write_spec(next, true);
                    next.write_return_line(Gate::Spec);
                });
            }
        }
        Stage::NeedsSpecApproval => add(Step::ApproveSpec, &|next| next.spec = Document::Approved),
        Stage::NeedsBuild => {
            if round == 0 && !state.build_ready && state.returns(Gate::Spec) < RETURN_BOUND {
                add(Step::ReturnSpec, &|next| next.add_return(Gate::Spec));
            }
            add(Step::Build, &|next| write_build(next));
        }
        Stage::NeedsSpecCheck => spec_check_steps(state, add),
        Stage::NeedsRework => add(Step::ReworkBuild, &|next| {
            write_build(next);
            next.rework_marks |= bit(round);
            next.handled = next.handled.union(next.findings());
        }),
        Stage::NeedsReview => review_steps(state, rules, add),
        Stage::NeedsDecision => {
            add(Step::Approve, &|next| {
                next.decision = Some((Verdict::Approve, number));
            });
            add(Step::Escalate, &|next| {
                next.decision = Some((Verdict::Escalate, number));
            });
        }
        Stage::NeedsHandover => {
            add(Step::Handover, &|next| next.handover = Handover::Completed);
            if state.handover == Handover::Missing {
                add(Step::HandoverUncertain, &|next| {
                    next.handover = Handover::Partial(number);
                    next.add_entry(Condition::UncertainHandover, number);
                });
            }
            add(Step::Drift, &|next| next.open_round(RoundKind::Drift));
            add(Step::DriftCrash, &|next| next.empty_round_folder = true);
        }
        _ => {}
    }
}

fn write_intent(state: &mut State, asks: bool) {
    state.intent = Document::Draft;
    state.intent_has_question = asks;
}

fn write_spec(state: &mut State, asks: bool) {
    state.spec = Document::Draft;
    state.spec_has_question = asks;
}

fn write_build(state: &mut State) {
    state.build_ready = true;
    state.build_has_question = false;
}

fn spec_check_steps(state: &State, add: &mut impl FnMut(Step, &dyn Fn(&mut State))) {
    let Some(latest) = state.rounds().last().copied() else {
        return;
    };
    let passed =
        |next: &mut State| next.change_latest_round(|round| round.spec_check_passed = true);
    if !latest.spec_copy_exists {
        add(Step::SyncCopy, &|next| {
            next.change_latest_round(|round| round.spec_copy_exists = true);
        });
    } else if state.spec == Document::Approved {
        add(Step::SpecCheckImplementation, &|next| passed(next));
        add(Step::SpecCheckSpec, &|next| {
            passed(next);
            next.spec = Document::Draft;
        });
        add(Step::SpecCheckDropReturn, &|next| {
            passed(next);
            next.spec = Document::Draft;
            next.drop_return_line(Gate::Spec);
        });
        add(Step::SpecCheckPartial, &|next| {
            next.change_latest_round(|round| {
                round.acceptance_outdated = round.result.is_some();
            });
            next.spec = Document::Draft;
        });
    } else {
        add(Step::SpecCheckFinish, &|next| passed(next));
    }
}

fn review_steps(state: &State, rules: Rules, add: &mut impl FnMut(Step, &dyn Fn(&mut State))) {
    let round = state.latest_round_number();
    if round == 0 || round == 1 && state.needs_rework(rules) && state.rework_is_done() {
        add(Step::OpenRound, &|next| {
            next.open_round(RoundKind::Automatic)
        });
        add(Step::OpenRoundCrash, &|next| next.empty_round_folder = true);
        return;
    }
    let record = |result| {
        move |next: &mut State| {
            next.change_latest_round(|round| {
                round.result = Some(result);
                round.acceptance_outdated = false;
            });
        }
    };
    // A `human-action` criterion has no result until the human has answered, so the round is not
    // clean before that (PRD-03 section 10.7, which wins over this step of PRD-14 section 10.4.1).
    let waits = state.has_human_action_criterion
        && !state.has_answered(Condition::HumanAction, round as u8);
    if !waits {
        add(Step::ReviewClean, &record(RoundResult::Clean));
    }
    add(Step::ReviewBad, &record(RoundResult::Changes));
    add(Step::ReviewFail, &record(RoundResult::FailedCriterion));
    if waits {
        add(Step::ReviewWait, &record(RoundResult::WaitsForHumanAction));
    }
}

/// `sync-entry`, or the answers to the open entry.
fn entry_steps(state: &State, rules: Rules, found: &mut Vec<(Step, State)>) {
    let Some(entry) = state.open_entry() else {
        if let Some((condition, number)) = state.unrecorded_condition(rules) {
            let mut next = *state;
            next.add_entry(condition, number);
            found.push((Step::SyncEntry, next));
        }
        return;
    };
    for answer in ANSWERS {
        let Some(next) = answered(state, answer) else {
            continue;
        };
        found.push((Step::Answer(answer), next));
        if answer == Answer::Note && entry.condition == Condition::BadRound {
            // The round file is written and the entry stays open.
            let mut written = *state;
            written.human_steps_left -= 1;
            let mut folder_only = written;
            written.keep_rounds(usize::from(entry.number));
            written.open_round(RoundKind::Human);
            folder_only.empty_round_folder = true;
            found.push((Step::AnswerNoteCrash, written));
            found.push((Step::AnswerNoteFolderCrash, folder_only));
        }
    }
}

/// `rework` and `revise`, which need no open entry.
fn human_steps(state: &State, stage: Stage, rules: Rules, found: &mut Vec<(Step, State)>) {
    if state.human_steps_left == 0 {
        return;
    }
    let mut spent = *state;
    spent.human_steps_left -= 1;
    let reworkable = matches!(
        stage,
        Stage::NeedsSpecCheck
            | Stage::NeedsRework
            | Stage::NeedsReview
            | Stage::NeedsDecision
            | Stage::NeedsHandover
    );
    let has_something_to_rework = state
        .rounds()
        .iter()
        .any(|round| round.complete_result().is_some())
        || state
            .rounds()
            .first()
            .is_some_and(|round| round.spec_copy_exists);
    if reworkable && has_something_to_rework {
        let mut opened = spent;
        opened.open_round(RoundKind::Human);
        found.push((Step::HumanRework, opened));
        let mut stopped = spent;
        stopped.empty_round_folder = true;
        found.push((Step::HumanReworkCrash, stopped));
    }

    // `revise` moves the rounds, the build, the decision, and the entries away.
    let mut moved = spent;
    moved.keep_rounds(0);
    moved.build_ready = false;
    moved.build_has_question = false;
    moved.rework_marks = 0;
    moved.decision = None;
    moved.handled = Default::default();
    moved.remove_entries();
    moved.handover = match state.handover {
        _ if rules.revise_moves_handover => Handover::Missing,
        Handover::Partial(round) => Handover::FromEarlierRevision(round),
        kept => kept,
    };
    moved.spec = Document::Missing;
    moved.spec_has_question = false;
    moved.remove_returns(Gate::Spec);
    let any_target = !rules.revise_needs_target_document;
    if state.intent != Document::Missing || any_target {
        let mut revised = moved;
        revised.intent = Document::Missing;
        revised.intent_has_question = false;
        revised.remove_returns(Gate::Intent);
        found.push((Step::ReviseIntent, revised));
    }
    if state.spec != Document::Missing || any_target {
        found.push((Step::ReviseSpec, moved));
    }
}
