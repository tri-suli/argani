//! The abstract model of the stage table (PRD-14 FR-QAS-006), run by `cargo xtask stage-model`.
//! It explores every state that a new task reaches and checks the properties, the regressions, and
//! the mutants of PRD-14 section 10.4. It never calls the stage derivation of the product.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

#[path = "stage_model/explore.rs"]
mod explore;
#[path = "stage_model/properties.rs"]
mod properties;
#[path = "stage_model/state.rs"]
mod state;
#[path = "stage_model/steps.rs"]
mod steps;

use explore::{ROUND_BOUND, explore};
use properties::{Bounds, shortest_walk, verify};
use state::{
    Condition, Document, Findings, Gate, Handover, MAXIMUM_HUMAN_STEPS, RoundKind, Rules, Stage,
    State, bit,
};
use steps::{Answer, RETURN_BOUND, Step, steps};

use Answer::{Cancel, Note};
use Stage::{
    Cancelled, NeedsBuild, NeedsDecision, NeedsHandover, NeedsHuman, NeedsIntake,
    NeedsIntentApproval, NeedsIntentFix, NeedsReview, NeedsRework, NeedsSpec, NeedsSpecApproval,
    NeedsSpecCheck, NeedsSpecFix,
};

/// Set by `cargo xtask stage-model --human-steps`.
const HUMAN_STEPS_VARIABLE: &str = "ARGANI_STAGE_MODEL_HUMAN_STEPS";
const DEFAULT_HUMAN_STEPS: u8 = 2;
/// Set by `cargo xtask`: the file that receives why a run failed, for the issue of the nightly suite.
const REPORT_VARIABLE: &str = "ARGANI_STAGE_MODEL_REPORT";

/// Reference state counts per human budget: without and with a `human-action` criterion. Those
/// without it are the ones of PRD-14 section 10.4.1. Those with it are counted from this model and are
/// lower than there, because a round is not clean before the human has answered for the criterion.
const REFERENCE_STATES: [[usize; 2]; 3] = [[2_117, 806], [48_593, 12_525], [778_779, 131_697]];
const REFERENCE_TOTAL: usize = 974_517;
/// Counts at 3 human steps, for which the table has no reference. They are recorded from this model, so
/// that a change of it is made on purpose.
const RECORDED_STATES_AT_THREE: [usize; 2] = [10_444_072, 1_182_367];

// req: FR-QAS-006 AC 1, FR-QAS-006 AC 2, FR-ART-018 AC 12, FR-FAC-036 AC 4
#[test]
fn every_exploration_holds_the_properties_and_the_reference_counts() {
    let requested = std::env::var(HUMAN_STEPS_VARIABLE).ok();
    let budget = requested
        .as_deref()
        .map_or(Some(DEFAULT_HUMAN_STEPS), |text| {
            text.parse()
                .ok()
                .filter(|steps| *steps <= MAXIMUM_HUMAN_STEPS)
        });
    assert!(
        budget.is_some(),
        "{HUMAN_STEPS_VARIABLE} must be a number from 0 to {MAXIMUM_HUMAN_STEPS}"
    );
    let budget = budget.unwrap_or_default();
    println!(
        "bounds: {RETURN_BOUND} returns per gate, {ROUND_BOUND} live rounds, {budget} human steps"
    );
    let started = Instant::now();
    let mut total = 0;
    for steps_left in 0..=budget {
        for (column, has_human_action) in [false, true].into_iter().enumerate() {
            let graph = explore(State::new(steps_left, has_human_action), Rules::TABLE);
            let bounds = verify(&graph, Rules::TABLE).map_err(|violation| violation.to_string());
            if let Err(violation) = &bounds {
                report(violation);
            }
            let count = graph.states.len();
            total += count;
            println!(
                "human steps {steps_left}, human-action criterion {has_human_action}: {count} states, {bounds:?}"
            );
            // P-8: a change of these maxima is a change of the model, to be made on purpose.
            let recorded = Bounds {
                // With the criterion, a third round without a human would need a clean one.
                rounds: if has_human_action { 2 } else { 4 },
                intent_returns: 3,
                spec_returns: 3,
            };
            assert_eq!(bounds, Ok(recorded));
            let reference = REFERENCE_STATES
                .get(usize::from(steps_left))
                .unwrap_or(&RECORDED_STATES_AT_THREE);
            assert_eq!(count, reference[column]);
        }
    }
    println!("total: {total} states, all properties hold");
    if usize::from(budget) + 1 == REFERENCE_STATES.len() {
        assert_eq!(total, REFERENCE_TOTAL);
    }
    // The limits are for the release build that `cargo xtask stage-model` runs, which always says
    // the budget.
    let (elapsed, peak) = (started.elapsed(), peak_memory());
    let memory = peak.map_or_else(|| "not measured".to_owned(), |bytes| bytes.to_string());
    println!(
        "time: {:.1} s, peak memory in bytes: {memory}",
        elapsed.as_secs_f64()
    );
    if requested.is_some() {
        let excess = over_limits(budget, elapsed, peak);
        if let Some(excess) = &excess {
            report(excess);
        }
        assert_eq!(excess, None);
    }
}

fn report(reason: &str) {
    if let Some(file) = std::env::var_os(REPORT_VARIABLE) {
        let file = Path::new(&file);
        let written = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(file, reason));
        if let Err(error) = written {
            println!("the report was not written: {error}");
        }
    }
}

/// The largest resident memory of this process in bytes, where the system tells it (Linux).
fn peak_memory() -> Option<u64> {
    let status = fs::read_to_string("/proc/self/status").ok()?;
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))?;
    let kibibytes: u64 = line.split_whitespace().next()?.parse().ok()?;
    Some(kibibytes * 1024)
}

/// NFR-QAS-003: what a run up to `budget` human steps exceeds.
fn over_limits(budget: u8, elapsed: Duration, peak: Option<u64>) -> Option<String> {
    let (minutes, gigabytes) = if budget < 3 { (5, 2) } else { (60, 8) };
    let slow = elapsed > Duration::from_secs(minutes * 60);
    let large = peak.is_some_and(|bytes| bytes > gigabytes * 1_000_000_000);
    (slow || large).then(|| {
        format!(
            "NFR-QAS-003 exceeded up to {budget} human steps: {} s of {} s, {peak:?} bytes of {gigabytes} GB",
            elapsed.as_secs(),
            minutes * 60
        )
    })
}

#[test]
fn a_run_over_its_time_or_memory_limit_fails() {
    let minutes = |number: u64| Duration::from_secs(number * 60);
    assert_eq!(over_limits(2, minutes(5), Some(2_000_000_000)), None);
    assert!(over_limits(2, minutes(6), None).is_some());
    assert!(over_limits(2, minutes(1), Some(2_000_000_001)).is_some());
    assert_eq!(over_limits(3, minutes(60), Some(8_000_000_000)), None);
    assert!(over_limits(3, minutes(61), None).is_some());
    assert!(over_limits(3, minutes(1), Some(8_000_000_001)).is_some());
}

/// `DEPAN` of PRD-14 section 10.4.3: a new task up to `needs-build`.
const FRONT: [Step; 4] = [
    Step::Intake,
    Step::ApproveIntent,
    Step::SpecWrite,
    Step::ApproveSpec,
];

/// The states of a fixed path from a new task, the new task first, with a budget of 3 human steps.
fn walk(rules: Rules, path: &[Step]) -> Vec<State> {
    let mut states = vec![State::new(3, false)];
    for wanted in path {
        let state = states[states.len() - 1];
        let next = steps(&state, rules)
            .into_iter()
            .find(|(step, _)| step == wanted);
        assert!(
            next.is_some(),
            "step '{wanted}' is not available at {:?}",
            state.stage(rules)
        );
        states.extend(next.map(|(_, state)| state));
    }
    states
}

fn stages(rules: Rules, states: &[State]) -> Vec<Stage> {
    states.iter().map(|state| state.stage(rules)).collect()
}

fn last(states: &[State]) -> State {
    states[states.len() - 1]
}

/// The labels of the steps at the end of a path, `revise` left out.
fn available(state: State) -> Vec<Step> {
    steps(&state, Rules::TABLE)
        .into_iter()
        .map(|(step, _)| step)
        .filter(|step| !step.is_revise())
        .collect()
}

/// `intake`, `approve-intent`, and three returns of the intent with their fixes in between.
fn third_intent_return() -> Vec<Step> {
    let cycle = [Step::ReturnIntent, Step::IntakeFix, Step::ApproveIntent];
    let mut path = vec![Step::Intake, Step::ApproveIntent];
    path.extend(cycle);
    path.extend(cycle);
    path.push(Step::ReturnIntent);
    path
}

/// The path of U-2 up to its `answer-note`.
fn answered_intent_returns() -> Vec<Step> {
    let mut path = third_intent_return();
    path.extend([Step::SyncEntry, Step::Answer(Note)]);
    path
}

/// The path of U-2.
fn intent_gate() -> Vec<Step> {
    let mut path = answered_intent_returns();
    path.push(Step::IntakeFix);
    path.extend([Step::ApproveIntent, Step::SpecWrite, Step::ApproveSpec]);
    path
}

/// P-7 at the third return of a gate, `path` ending with that return.
fn assert_third_return_waits(path: &[Step], gate: Gate) {
    let mut path = path.to_vec();
    assert_eq!(
        available(last(&walk(Rules::TABLE, &path))),
        [Step::SyncEntry]
    );
    path.push(Step::SyncEntry);
    let waiting = last(&walk(Rules::TABLE, &path));
    let entry = waiting
        .open_entry()
        .map(|entry| (entry.condition, entry.number));
    assert_eq!(entry, Some((Condition::ReturnsUsedUp(gate), 3)));
    assert_eq!(
        available(waiting),
        [Step::Answer(Note), Step::Answer(Cancel)]
    );
    path.push(Step::Answer(Note));
    let answered = last(&walk(Rules::TABLE, &path));
    assert_eq!((answered.returns(gate), answered.return_line(gate)), (3, 2));
}

// req: FR-QAS-006
#[test]
fn u1_a_spec_check_in_round_one_still_needs_rework() {
    let mut path = FRONT.to_vec();
    path.extend([
        Step::Build,
        Step::OpenRound,
        Step::ReviewBad,
        Step::SyncCopy,
        Step::SpecCheckPartial,
        Step::SpecCheckFinish,
        Step::ApproveSpec,
        Step::ReworkBuild,
        Step::OpenRound,
    ]);
    let states = walk(Rules::TABLE, &path);
    assert_eq!(
        stages(Rules::TABLE, &states)[FRONT.len()..],
        [
            NeedsBuild,
            NeedsReview,
            NeedsReview,
            NeedsSpecCheck,
            NeedsSpecCheck,
            NeedsSpecCheck,
            NeedsSpecApproval,
            NeedsRework,
            NeedsReview,
            NeedsReview,
        ]
    );
    let rounds = last(&states).rounds().to_vec();
    assert_eq!(rounds.len(), 2);
    assert_eq!(rounds[1].kind, RoundKind::Automatic);
}

// req: FR-QAS-006, FR-ART-030 AC 5
#[test]
fn u2_the_third_return_of_the_intent_waits_for_a_human() {
    assert_eq!(
        stages(Rules::TABLE, &walk(Rules::TABLE, &intent_gate())),
        [
            NeedsIntake,
            NeedsIntentApproval,
            NeedsSpec,
            NeedsIntentFix,
            NeedsIntentApproval,
            NeedsSpec,
            NeedsIntentFix,
            NeedsIntentApproval,
            NeedsSpec,
            NeedsHuman,
            NeedsHuman,
            NeedsIntentFix,
            NeedsIntentApproval,
            NeedsSpec,
            NeedsSpecApproval,
            NeedsBuild,
        ]
    );
    assert_third_return_waits(&third_intent_return(), Gate::Intent);
}

// req: FR-QAS-006, FR-ART-030 AC 5
#[test]
fn u3_the_third_return_of_the_spec_waits_for_a_human() {
    let cycle = [Step::ReturnSpec, Step::SpecFix, Step::ApproveSpec];
    let mut path = intent_gate();
    let start = path.len();
    path.extend(cycle);
    path.extend(cycle);
    path.push(Step::ReturnSpec);
    assert_third_return_waits(&path, Gate::Spec);
    path.extend([Step::SyncEntry, Step::Answer(Note)]);
    path.extend([Step::SpecFix, Step::ApproveSpec, Step::Build]);
    let states = walk(Rules::TABLE, &path);
    assert_eq!(
        stages(Rules::TABLE, &states)[start + 1..],
        [
            NeedsSpecFix,
            NeedsSpecApproval,
            NeedsBuild,
            NeedsSpecFix,
            NeedsSpecApproval,
            NeedsBuild,
            NeedsHuman,
            NeedsHuman,
            NeedsSpecFix,
            NeedsSpecApproval,
            NeedsBuild,
            NeedsReview,
        ]
    );
    let end = last(&states);
    assert!(!end.return_is_open(Gate::Intent) && !end.return_is_open(Gate::Spec));
}

// req: FR-QAS-006, FR-ART-030 AC 5
#[test]
fn u4_revise_of_the_spec_without_a_spec_is_refused() {
    let mut path = answered_intent_returns();
    let state = last(&walk(Rules::TABLE, &path));
    let found: Vec<Step> = steps(&state, Rules::TABLE)
        .into_iter()
        .map(|(step, _)| step)
        .collect();
    assert!(!found.contains(&Step::ReviseSpec) && found.contains(&Step::ReviseIntent));
    path.extend([Step::IntakeFix, Step::ApproveIntent, Step::SpecWrite]);
    let states = stages(Rules::TABLE, &walk(Rules::TABLE, &path));
    assert_eq!(
        states[states.len() - 4..],
        [
            NeedsIntentFix,
            NeedsIntentApproval,
            NeedsSpec,
            NeedsSpecApproval
        ]
    );
}

/// The path of U-5.
fn revise_after_an_uncertain_handover() -> Vec<Step> {
    let mut path = FRONT.to_vec();
    path.extend([
        Step::Build,
        Step::OpenRound,
        Step::ReviewClean,
        Step::Approve,
        Step::HandoverUncertain,
        Step::ReviseSpec,
        Step::SpecWrite,
        Step::ApproveSpec,
        Step::Build,
        Step::OpenRound,
        Step::ReviewClean,
        Step::Approve,
    ]);
    path
}

// req: FR-QAS-006, FR-ART-030 AC 5
#[test]
fn u5_revise_moves_the_handover_away() {
    let states = walk(Rules::TABLE, &revise_after_an_uncertain_handover());
    let found = stages(Rules::TABLE, &states);
    assert_eq!(
        found[found.len() - 6..],
        [
            NeedsSpecApproval,
            NeedsBuild,
            NeedsReview,
            NeedsReview,
            NeedsDecision,
            NeedsHandover,
        ]
    );
    assert_eq!(last(&states).handover, Handover::Missing);
}

// req: FR-QAS-006, FR-ART-030 AC 5
#[test]
fn u6_a_spec_check_that_drops_the_return_line_brings_no_spec_fix_back() {
    let mut path = FRONT.to_vec();
    path.extend([
        Step::ReturnSpec,
        Step::SpecFix,
        Step::ApproveSpec,
        Step::Build,
        Step::OpenRound,
        Step::ReviewBad,
        Step::SyncCopy,
        Step::SpecCheckDropReturn,
        Step::ApproveSpec,
        Step::ReworkBuild,
    ]);
    let states = walk(Rules::TABLE, &path);
    let found = stages(Rules::TABLE, &states);
    assert_eq!(
        found[found.len() - 5..],
        [
            NeedsSpecCheck,
            NeedsSpecCheck,
            NeedsSpecApproval,
            NeedsRework,
            NeedsReview,
        ]
    );
    let first_review = found.iter().position(|stage| *stage == NeedsReview);
    assert!(first_review.is_some_and(|start| !found[start..].contains(&NeedsSpecFix)));
    assert_eq!(last(&states).return_line(Gate::Spec), 0);
}

// req: FR-QAS-006
#[test]
fn u7_cancel_on_the_third_return_cancels_the_task() {
    let mut path = third_intent_return();
    path.extend([Step::SyncEntry, Step::Answer(Cancel)]);
    let states = walk(Rules::TABLE, &path);
    assert_eq!(last(&states).stage(Rules::TABLE), Cancelled);
}

// req: FR-QAS-006 AC 3
#[test]
fn mutant_1_the_old_round_one_rule_skips_the_rework() {
    let mutant = Rules {
        spec_copy_keeps_round_one_in_rework: false,
        ..Rules::TABLE
    };
    let mut path = FRONT.to_vec();
    path.extend([
        Step::Build,
        Step::OpenRound,
        Step::ReviewBad,
        Step::SyncCopy,
        Step::SpecCheckPartial,
        Step::ApproveSpec,
        Step::ReviewClean,
    ]);
    let states = walk(mutant, &path);
    assert_eq!(
        stages(mutant, &states)[FRONT.len()..],
        [
            NeedsBuild,
            NeedsReview,
            NeedsReview,
            NeedsSpecCheck,
            NeedsSpecCheck,
            NeedsSpecApproval,
            NeedsReview,
            NeedsDecision,
        ]
    );
    assert_eq!(last(&states).rounds().len(), 1);
    // The table still runs the spec check where the mutant asks for approval.
    path.truncate(path.len() - 2);
    assert_eq!(
        last(&walk(Rules::TABLE, &path)).stage(Rules::TABLE),
        NeedsSpecCheck
    );
}

// req: FR-QAS-006 AC 3
#[test]
fn mutant_2_revise_without_its_document_asks_the_answered_entry_again() {
    let mutant = Rules {
        revise_needs_target_document: false,
        ..Rules::TABLE
    };
    let mut path = answered_intent_returns();
    path.push(Step::ReviseSpec);
    let states = walk(mutant, &path);
    let found = stages(mutant, &states);
    assert_eq!(found[found.len() - 2..], [NeedsIntentFix, NeedsHuman]);
    let end = last(&states);
    assert!(end.entries().is_empty() && end.spec == Document::Missing);
}

/// The list of P-10 after `steps` from a new task up to `needs-build`, `build`, and `open-round`.
fn unhandled_after(steps: &[Step]) -> Findings {
    let mut path = FRONT.to_vec();
    path.extend([Step::Build, Step::OpenRound]);
    path.extend(steps);
    let state = last(&walk(Rules::TABLE, &path));
    assert_eq!(state.stage(Rules::TABLE), NeedsSpecCheck);
    state.unhandled_findings()
}

// The lists below are written from the examples of PRD-03 section 10.7, because P-10 compares two
// values that the model derives from the same findings.
#[test]
fn a_human_rework_lists_the_changes_of_the_round_before() {
    assert_eq!(
        unhandled_after(&[Step::ReviewBad, Step::HumanRework]),
        Findings {
            changes: bit(1),
            failures: 0,
            notes: 0
        }
    );
}

#[test]
fn a_second_human_rework_also_lists_the_note_of_the_first() {
    assert_eq!(
        unhandled_after(&[Step::ReviewBad, Step::HumanRework, Step::HumanRework]),
        Findings {
            changes: bit(1),
            failures: 0,
            notes: bit(2)
        }
    );
}

#[test]
fn a_failed_criterion_is_listed() {
    assert_eq!(
        unhandled_after(&[Step::ReviewFail, Step::HumanRework]),
        Findings {
            changes: 0,
            failures: bit(1),
            notes: 0
        }
    );
}

#[test]
fn the_reported_cycle_is_the_one_nearest_to_the_first_state() {
    // 0 -> 1 -> 2 -> 3 -> 1
    let edges: [&[u32]; 4] = [&[1], &[2], &[3], &[1]];
    let cycle = (0..edges.len()).find_map(|start| {
        shortest_walk(
            start,
            (),
            |index| edges[index],
            |(), _, _| (),
            |to, ()| to == start,
        )
    });
    assert_eq!(cycle, Some(vec![1, 2, 3, 1]));
}

// req: FR-QAS-006 AC 3
#[test]
fn mutant_3_revise_that_keeps_the_handover_skips_its_steps() {
    let mutant = Rules {
        revise_moves_handover: false,
        ..Rules::TABLE
    };
    let states = walk(mutant, &revise_after_an_uncertain_handover());
    let end = last(&states);
    assert_eq!(end.stage(mutant), NeedsHandover);
    assert_eq!(end.handover, Handover::FromEarlierRevision(1));
    let found = verify(&explore(State::new(1, false), mutant), mutant);
    assert_eq!(
        found.err().map(|violation| violation.property),
        Some("handover steps of an earlier revision skipped")
    );
}

// req: FR-QAS-006 AC 3, FR-QAS-006 AC 4
#[test]
fn mutant_4_without_the_returns_used_up_condition_a_fourth_return_is_written() {
    let mutant = Rules {
        returns_used_up_condition: false,
        ..Rules::TABLE
    };
    let found = verify(&explore(State::new(0, false), mutant), mutant);
    assert!(found.is_err());
    let Err(violation) = found else {
        return;
    };
    println!("{violation}");
    assert_eq!(violation.property, "P-7 (returns written without a human)");
    assert!(violation.path.iter().all(|step| !step.is_human()));
    let returns = |wanted| {
        violation
            .path
            .iter()
            .filter(|step| **step == wanted)
            .count()
    };
    assert_eq!(
        returns(Step::ReturnIntent).max(returns(Step::ReturnSpec)),
        4
    );
}
