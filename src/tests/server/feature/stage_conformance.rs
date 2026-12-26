//! Conformance of the implementation with the model of the stage table (PRD-14 FR-QAS-007). Every
//! state of the model up to a budget of human steps is built as a real task folder, its stage is
//! derived by the core library and compared, and each step that the binary or the human takes is
//! run as its action and compared with the target of the model.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use argani_core::home::{Project, TaskSnapshot};
use argani_core::stage::{self, Condition as Missing, Finding, Stage as Derived, Waiting};
use serde_json::{Value, json};

#[path = "stage_conformance/bench.rs"]
mod bench;
#[expect(dead_code, reason = "the properties of the model are for stage_model")]
#[path = "stage_model/explore.rs"]
mod explore;
#[path = "stage_conformance/folder.rs"]
mod folder;
#[path = "stage_conformance/read_back.rs"]
mod read_back;
#[path = "stage_model/state.rs"]
mod state;
#[expect(dead_code, reason = "the properties of the model are for stage_model")]
#[path = "stage_model/steps.rs"]
mod steps;

use bench::{Bench, home, temporary_folder, write_folder};
use explore::{Graph, explore};
use folder::{build_folder, entry_round, human_answer, reason, source};
use read_back::read_back;
use state::{Condition, MAXIMUM_HUMAN_STEPS, RoundKind, RoundResult, Rules, Stage, State, bit};
use steps::{Step, steps};

/// Set by `cargo xtask stage-model --conformance-steps`.
const HUMAN_STEPS_VARIABLE: &str = "ARGANI_STAGE_MODEL_CONFORMANCE_STEPS";
/// Set by `cargo xtask`: the file that receives why a run failed, for the issue of the nightly suite.
const REPORT_VARIABLE: &str = "ARGANI_STAGE_MODEL_REPORT";
/// How many fixed states the binary derives too.
const STATES_THROUGH_BINARY: usize = 1_000;
/// The states that `cannot_be_built` skips up to 0, 1, and 2 human steps, so that a wider rule
/// does not pass unnoticed.
const SKIPPED_STATES: [usize; 3] = [1_026, 26_184, 448_678];

/// The stage derivation under test.
type Derivation = fn(Option<&TaskSnapshot>, Option<&Project>) -> Derived;

fn model_name(stage: Stage) -> &'static str {
    match stage {
        Stage::Error => "error",
        Stage::Cancelled => "cancelled",
        Stage::Done => "done",
        Stage::NeedsHuman => "needs-human",
        Stage::NeedsIntake => "needs-intake",
        Stage::NeedsIntentFix => "needs-intent-fix",
        Stage::NeedsIntentApproval => "needs-intent-approval",
        Stage::NeedsSpecCheck => "needs-spec-check",
        Stage::NeedsSpec => "needs-spec",
        Stage::NeedsSpecFix => "needs-spec-fix",
        Stage::NeedsSpecApproval => "needs-spec-approval",
        Stage::NeedsBuild => "needs-build",
        Stage::NeedsRework => "needs-rework",
        Stage::NeedsReview => "needs-review",
        Stage::NeedsDecision => "needs-decision",
        Stage::NeedsHandover => "needs-handover",
    }
}

/// The stage of the model with its round, the findings of a spec check, and, at `needs-human`,
/// its condition.
fn expected(state: &State) -> String {
    let stage = state.stage(Rules::TABLE);
    let (name, round) = (model_name(stage), state.latest_round_number());
    match stage {
        Stage::NeedsHuman => {}
        Stage::NeedsSpecCheck => {
            let found = state.unhandled_findings();
            let kinds = [
                ("changes", found.changes),
                ("failure", found.failures),
                ("note", found.notes),
            ];
            let outstanding: Vec<String> = (1..round)
                .flat_map(|earlier| {
                    let of_round = kinds.iter().filter(move |(_, set)| set & bit(earlier) != 0);
                    of_round.map(move |(kind, _)| format!("{kind} {earlier}"))
                })
                .collect();
            return format!("{name} {round} {outstanding:?}");
        }
        // Rule 13 opens round 1, or round 2 after the rework of round 1.
        Stage::NeedsReview => {
            let second = round == 1 && state.needs_rework(Rules::TABLE) && state.rework_is_done();
            let next = if round == 0 || second {
                round + 1
            } else {
                round
            };
            return format!("{name} {next}");
        }
        Stage::NeedsRework | Stage::NeedsDecision | Stage::NeedsHandover => {
            return format!("{name} {round}");
        }
        _ => return name.to_owned(),
    }
    let open = (1..).zip(state.entries()).find(|(_, entry)| entry.open);
    if let Some((visit, entry)) = open {
        let (condition, number) = (entry.condition, entry.number);
        return format!(
            "needs-human open {visit} {} {:?}",
            reason(state, condition, number),
            entry_round(condition, number).map(u32::from)
        );
    }
    let missing = state.unrecorded_condition(Rules::TABLE);
    missing.map_or_else(String::new, |(condition, number)| {
        format!(
            "needs-human missing {} {:?} {}",
            reason(state, condition, number),
            entry_round(condition, number).map(u32::from),
            source(condition, number)
        )
    })
}

fn finding(found: &Finding) -> String {
    match found {
        Finding::Review { round, .. } => format!("changes {round}"),
        Finding::Criterion { round, .. } => format!("failure {round}"),
        Finding::HumanNote { round } => format!("note {round}"),
    }
}

/// The same words for a stage of the implementation.
fn described(stage: &Derived) -> String {
    match stage {
        Derived::NeedsHuman(Waiting::Open {
            visit,
            reason,
            round,
            ..
        }) => format!("needs-human open {visit} {reason} {round:?}"),
        Derived::NeedsHuman(Waiting::Missing(condition)) => format!(
            "needs-human missing {} {:?} {}",
            Missing::reason(condition),
            condition.round(),
            condition.source()
        ),
        Derived::Error(problem) => format!("error {problem:?}"),
        Derived::NeedsSpecCheck { round, outstanding } => {
            let outstanding: Vec<String> = outstanding.iter().map(finding).collect();
            format!("{} {round} {outstanding:?}", stage.name())
        }
        Derived::NeedsReview { round }
        | Derived::NeedsRework { round }
        | Derived::NeedsDecision { round }
        | Derived::NeedsHandover { round } => format!("{} {round}", stage.name()),
        other => other.name().to_owned(),
    }
}

struct Check {
    bench: Bench,
    derive: Derivation,
}

impl Check {
    fn difference(
        &self,
        graph: &Graph,
        index: usize,
        step: Option<Step>,
        kind: &str,
        model: &str,
        implementation: &str,
    ) -> String {
        let mut path: Vec<String> = graph
            .path_to(index)
            .iter()
            .map(ToString::to_string)
            .collect();
        path.extend(step.map(|step| step.to_string()));
        format!(
            "{kind}\npath: {}\nhuman-action criterion: {}\nmodel: {model}\n\
             implementation: {implementation}\nfolder:\n{}",
            path.join(", "),
            graph.states[index].has_human_action_criterion,
            self.bench.listing()
        )
    }

    fn derived(&self) -> String {
        described(&(self.derive)(
            Some(&self.bench.read()),
            Some(&self.bench.project),
        ))
    }

    /// The stage of one state, then the state that each action of its steps leaves.
    fn state(&self, graph: &Graph, index: usize) -> Result<(), String> {
        let state = graph.states[index];
        let start = build_folder(&state);
        self.bench.write(&start);
        let back = read_back(&self.bench.read(), &state);
        if back.as_ref() != Ok(&state) {
            let found = format!("{back:?}");
            return Err(self.difference(graph, index, None, "folder", "the state", &found));
        }
        let (model, implementation) = (expected(&state), self.derived());
        if model != implementation {
            return Err(self.difference(graph, index, None, "stage", &model, &implementation));
        }
        for (step, next) in steps(&state, Rules::TABLE) {
            if !has_action(step) {
                continue;
            }
            if let Err(refused) = self.bench.take(step, &start) {
                let kind = format!("action '{step}'");
                return Err(self.difference(graph, index, Some(step), &kind, "done", &refused));
            }
            let back = read_back(&self.bench.read(), &next);
            if back.as_ref() != Ok(&next) {
                let kind = format!("state after '{step}'");
                let (model, found) = (format!("{next:?}"), format!("{back:?}"));
                return Err(self.difference(graph, index, Some(step), &kind, &model, &found));
            }
            let (model, implementation) = (expected(&next), self.derived());
            if model != implementation {
                let kind = format!("stage after '{step}'");
                return Err(self.difference(
                    graph,
                    index,
                    Some(step),
                    &kind,
                    &model,
                    &implementation,
                ));
            }
        }
        Ok(())
    }
}

/// Whether the binary takes this step, or the human, whose steps the binary writes.
fn is_binary_or_human(step: Step) -> bool {
    step.is_human()
        || matches!(
            step,
            Step::ApproveIntent
                | Step::ApproveSpec
                | Step::SyncCopy
                | Step::SyncEntry
                | Step::OpenRound
                | Step::OpenRoundCrash
                | Step::Handover
                | Step::HandoverUncertain
        )
}

/// Opening a round and the handover have no action until the factory step is built (FR-FAC).
fn has_action(step: Step) -> bool {
    is_binary_or_human(step)
        && !matches!(
            step,
            Step::OpenRound | Step::OpenRoundCrash | Step::Handover | Step::HandoverUncertain
        )
}

/// A state that no task folder can hold: the latest round of a task with a `human-action`
/// criterion is clean before the human has answered for it. The stage table wins over the model
/// (PRD-14 section 10.4): it calls a round clean only when every criterion has `Result: PASS`, and
/// that one has no entry until the answer (PRD-03 section 10.7), but the step `review-clean` of
/// the model (section 10.4.1) does not wait for it.
fn cannot_be_built(state: &State) -> bool {
    let number = state.latest_round_number();
    state.has_human_action_criterion
        && state
            .rounds()
            .last()
            .is_some_and(|latest| latest.complete_result() == Some(RoundResult::Clean))
        && human_answer(state, number).is_none()
}

/// The states of `graph` whose folder is not compared yet. Two states that differ only in what no
/// file holds, the handled findings and the human budget, give the same folder and the same steps.
/// Without a budget there is no human step, so that stays apart.
fn new_folders(graph: &Graph, seen: &mut HashSet<State>) -> Vec<usize> {
    let states = graph.states.iter().enumerate();
    states
        .filter(|(_, state)| {
            let mut key = **state;
            key.handled = Default::default();
            key.human_steps_left = key.human_steps_left.min(1);
            !cannot_be_built(state) && seen.insert(key)
        })
        .map(|(index, _)| index)
        .collect()
}

/// The first difference at `states` of `graph` in the order of the exploration, so with a
/// shortest path.
fn first_difference(graph: &Graph, states: &[usize], derive: Derivation) -> Option<String> {
    let next = AtomicUsize::new(0);
    let first = Mutex::new(None::<(usize, String)>);
    let found = AtomicBool::new(false);
    let workers = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|scope| {
        for _ in 0..workers {
            scope.spawn(|| {
                let check = Check {
                    bench: Bench::new(),
                    derive,
                };
                // The states are taken in order, so no later one can come before a difference.
                while !found.load(Ordering::Relaxed) {
                    let Some(&index) = states.get(next.fetch_add(1, Ordering::Relaxed)) else {
                        break;
                    };
                    if let Err(report) = check.state(graph, index) {
                        found.store(true, Ordering::Relaxed);
                        let mut first = first.lock().unwrap();
                        if first.as_ref().is_none_or(|(other, _)| index < *other) {
                            *first = Some((index, report));
                        }
                    }
                }
            });
        }
    });
    first.into_inner().unwrap().map(|(_, report)| report)
}

fn graphs(budget: u8) -> impl Iterator<Item = (u8, bool, Graph)> {
    (0..=budget).flat_map(|steps_left| {
        [false, true].into_iter().map(move |has_human_action| {
            let start = State::new(steps_left, has_human_action);
            (steps_left, has_human_action, explore(start, Rules::TABLE))
        })
    })
}

#[test]
fn every_state_and_action_conforms_to_the_model() {
    let requested = std::env::var(HUMAN_STEPS_VARIABLE).ok();
    let budget = requested
        .as_deref()
        .map_or(Ok(0), str::parse::<u8>)
        .ok()
        .filter(|steps| *steps <= MAXIMUM_HUMAN_STEPS)
        .expect("the conformance budget is a number from 0 to 3");
    let started = Instant::now();
    let (mut states, mut folders, mut unbuildable) = (0, 0, 0);
    let mut seen = HashSet::new();
    let mut without_action = BTreeMap::new();
    for (steps_left, has_human_action, graph) in graphs(budget) {
        states += graph.states.len();
        unbuildable += graph.states.iter().filter(|s| cannot_be_built(s)).count();
        // Both graphs of this budget are explored once the one with the criterion is.
        let locked = SKIPPED_STATES.get(usize::from(steps_left));
        if let Some(&locked) = locked.filter(|_| has_human_action)
            && unbuildable != locked
        {
            fail(&format!(
                "{unbuildable} states are skipped up to {steps_left} human steps, not {locked}"
            ));
        }
        for state in &graph.states {
            for (step, _) in steps(state, Rules::TABLE) {
                if is_binary_or_human(step) && !has_action(step)
                    || matches!(step, Step::Drift | Step::DriftCrash)
                {
                    *without_action.entry(step.to_string()).or_insert(0) += 1;
                }
            }
        }
        let new = new_folders(&graph, &mut seen);
        folders += new.len();
        println!(
            "human steps {steps_left}, human-action criterion {has_human_action}: {} states, {} new folders",
            graph.states.len(),
            new.len()
        );
        if let Some(report) = first_difference(&graph, &new, stage::derive) {
            fail(&report);
        }
    }
    let elapsed = started.elapsed();
    println!(
        "total: {states} states, {folders} folders conform; time: {:.1} s",
        elapsed.as_secs_f64()
    );
    println!(
        "NOT compared: {unbuildable} states that no folder can hold, the latest round is clean \
         before the human answers for its human-action criterion"
    );
    println!(
        "NOT compared: steps of the model without an action, with the states that offer them:"
    );
    for (step, count) in without_action {
        println!("  {step}: {count}");
    }
    println!("NOT compared: the actions of a factory step (PRD-14 section 10.4.6)");
    // NFR-QAS-003, for the release build of `cargo xtask stage-model`.
    let minutes = match budget {
        1 => Some(10),
        2 => Some(180),
        _ => None,
    };
    if let Some(minutes) = minutes.filter(|_| requested.is_some())
        && elapsed > Duration::from_secs(minutes * 60)
    {
        fail(&format!(
            "NFR-QAS-003 exceeded: conformance up to {budget} human steps took {} s of {} s",
            elapsed.as_secs(),
            minutes * 60
        ));
    }
}

/// Fails the test and leaves the reason for the issue of the nightly suite.
fn fail(reason: &str) -> ! {
    if let Some(file) = std::env::var_os(REPORT_VARIABLE)
        && let Err(error) = fs::write(file, reason)
    {
        println!("the report was not written: {error}");
    }
    panic!("{reason}");
}

/// An implementation whose rule 13 opens round 3 by itself where the table waits for the human.
fn opens_round_three(snapshot: Option<&TaskSnapshot>, project: Option<&Project>) -> Derived {
    match stage::derive(snapshot, project) {
        Derived::NeedsHuman(Waiting::Missing(Missing::RoundProblems {
            round: 2,
            drift: false,
        })) => Derived::NeedsReview { round: 3 },
        other => other,
    }
}

// req: FR-QAS-007 AC 2
#[test]
fn a_round_three_that_opens_by_itself_fails_with_its_path() {
    let (_, _, graph) = graphs(0).next().unwrap();
    let states = new_folders(&graph, &mut HashSet::new());
    let report = first_difference(&graph, &states, opens_round_three).expect("the mutant is found");
    println!("{report}");
    let path = report.lines().nth(1).unwrap_or_default();
    assert!(path.ends_with("open-round, review-bad"), "{report}");
    assert!(
        report.contains("implementation: needs-review 3\n"),
        "{report}"
    );
}

/// An implementation whose rule 13 reviews round 1 again where the table opens round 2.
fn reviews_round_one_again(snapshot: Option<&TaskSnapshot>, project: Option<&Project>) -> Derived {
    match stage::derive(snapshot, project) {
        Derived::NeedsReview { round: 2 } => Derived::NeedsReview { round: 1 },
        other => other,
    }
}

#[test]
fn a_second_round_with_the_number_of_the_first_fails() {
    let (_, _, graph) = graphs(0).next().unwrap();
    let states = new_folders(&graph, &mut HashSet::new());
    let report = first_difference(&graph, &states, reviews_round_one_again);
    let report = report.expect("the mutant is found");
    assert!(
        report.contains("model: needs-review 2\nimplementation: needs-review 1\n"),
        "{report}"
    );
}

#[test]
fn skips_only_a_latest_round_that_is_clean_before_the_answer() {
    let with_result = |has_human_action, result| {
        let mut state = State::new(0, has_human_action);
        state.open_round(RoundKind::Automatic);
        state.change_latest_round(|round| round.result = result);
        state
    };
    let clean = with_result(true, Some(RoundResult::Clean));
    assert!(cannot_be_built(&clean));
    let mut asked = clean;
    asked.add_entry(Condition::HumanAction, 1);
    assert!(cannot_be_built(&asked));
    let mut answered = asked;
    answered.close_entries();
    assert!(!cannot_be_built(&answered));
    let mut drifted = clean;
    drifted.open_round(RoundKind::Drift);
    assert!(!cannot_be_built(&drifted));
    let mut outdated = clean;
    outdated.change_latest_round(|round| round.acceptance_outdated = true);
    assert!(!cannot_be_built(&outdated));
    assert!(!cannot_be_built(&State::new(0, true)));
    assert!(!cannot_be_built(&with_result(
        false,
        Some(RoundResult::Clean)
    )));
    for result in [
        None,
        Some(RoundResult::Changes),
        Some(RoundResult::FailedCriterion),
        Some(RoundResult::WaitsForHumanAction),
    ] {
        assert!(!cannot_be_built(&with_result(true, result)), "{result:?}");
    }
}

/// What `board` says of a task: the stage, and at `needs-human` the reason, visit, and round.
fn on_the_board(state: &State) -> Value {
    let stage = state.stage(Rules::TABLE);
    let (mut reason_of, mut visit, mut round) = (None, None, None);
    if stage == Stage::NeedsHuman {
        let open = (1..).zip(state.entries()).find(|(_, entry)| entry.open);
        let entry = match open {
            Some((number, entry)) => {
                visit = Some(number);
                Some((entry.condition, entry.number))
            }
            None => state.unrecorded_condition(Rules::TABLE),
        };
        if let Some((condition, number)) = entry {
            reason_of = Some(reason(state, condition, number));
            round = entry_round(condition, number);
        }
    }
    json!({"stage": model_name(stage), "reason": reason_of, "visit": visit, "round": round})
}

#[test]
fn the_binary_derives_the_fixed_states_as_the_model_does() {
    let all: Vec<State> = graphs(0)
        .flat_map(|(_, _, graph)| graph.states)
        .filter(|state| !cannot_be_built(state))
        .collect();
    let states: Vec<State> = (0..STATES_THROUGH_BINARY)
        .map(|index| all[index * all.len() / STATES_THROUGH_BINARY])
        .collect();
    let folder = temporary_folder();
    let home = home(folder.path());
    let tasks = home.tasks_folder("web");
    for (number, state) in (1..).zip(&states) {
        write_folder(&tasks.join(format!("{number:02}-a")), &build_folder(state));
    }
    let output = Command::new(env!("CARGO_BIN_EXE_argani"))
        .args(["board", "--all"])
        .env("ARGANI_HOME", home.root())
        .current_dir(folder.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let board: Value = serde_json::from_slice(&output.stdout).unwrap();
    let found = board["data"]["projects"][0]["tasks"].as_array().unwrap();
    assert_eq!(found.len(), states.len());
    for (task, state) in found.iter().zip(&states) {
        let shown = json!({
            "stage": task["stage"], "reason": task["reason"],
            "visit": task["visit"], "round": task["round"],
        });
        assert_eq!(shown, on_the_board(state), "{} {state:?}", task["code"]);
    }
}
