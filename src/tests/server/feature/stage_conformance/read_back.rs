//! The model state that the files of a task folder stand for, to compare with the target of a step.

use std::collections::BTreeSet;

use argani_core::home::TaskSnapshot;

use super::folder::{self, OUTDATED_CLAIM};
use super::state::{
    Condition, Document, GATES, Gate, Handover, RoundKind, RoundResult, State, Verdict, bit,
};

fn text<'a>(snapshot: &'a TaskSnapshot, name: &str) -> Option<&'a str> {
    let content = snapshot.files.get(name)?.as_deref()?;
    std::str::from_utf8(content).ok()
}

/// The value of the first `key:` line.
fn value<'a>(content: &'a str, key: &str) -> Option<&'a str> {
    content
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .map(str::trim)
}

fn number<T: std::str::FromStr>(content: &str, key: &str) -> Option<T> {
    value(content, key)?.parse().ok()
}

fn asks(content: &str) -> bool {
    content
        .split_once("## Questions for human\n")
        .is_some_and(|(_, after)| after.starts_with("Question:"))
}

fn document(content: Option<&str>) -> (Document, bool) {
    content.map_or((Document::Missing, false), |content| {
        let draft = value(content, "Status") == Some("draft");
        let status = if draft {
            Document::Draft
        } else {
            Document::Approved
        };
        (status, asks(content))
    })
}

fn condition(entry: &str) -> Result<(Condition, u8), String> {
    let reason = value(entry, "Reason").unwrap_or_default();
    let source = value(entry, "Source").unwrap_or_default();
    let round = number(entry, "Round").unwrap_or(0);
    let found = match reason {
        "agent-question" => match source {
            "intent.md" => Condition::IntentQuestion,
            "spec.md" => Condition::SpecQuestion,
            "build.md" => Condition::BuildQuestion,
            "decision.md" => Condition::DecisionQuestion,
            _ => return Err(format!("a question of '{source}'")),
        },
        "review-rounds-used-up" | "change-outside-task" => Condition::BadRound,
        "repeated-change-outside-task" => Condition::SecondDrift,
        "human-action-needed" => Condition::HumanAction,
        "handover-uncertain" => Condition::UncertainHandover,
        "returns-used-up" => {
            let found = GATES.into_iter().find_map(|gate| {
                (1..=u8::MAX)
                    .find(|number| {
                        folder::source(Condition::ReturnsUsedUp(gate), *number) == source
                    })
                    .map(|number| (Condition::ReturnsUsedUp(gate), number))
            });
            return found.ok_or_else(|| format!("a return entry of '{source}'"));
        }
        _ => return Err(format!("the reason '{reason}'")),
    };
    Ok((found, round))
}

/// Adds the entries of `needs-human.md`; only the last one may be open.
fn entries(content: &str, state: &mut State) -> Result<(), String> {
    for entry in content.split("\n## Visit ").skip(1) {
        if state.open_entry().is_some() {
            return Err("an open entry that is not the last one".to_owned());
        }
        let (condition, number) = condition(entry)?;
        state.add_entry(condition, number);
        if value(entry, "Answered").is_some() {
            state.close_entries();
        }
    }
    Ok(())
}

fn result(
    snapshot: &TaskSnapshot,
    state: &State,
    round: usize,
    acceptance: &str,
) -> Option<RoundResult> {
    let review = text(snapshot, &format!("review/round-{round}/review-code.md"))?;
    let human_missing = state.has_human_action_criterion && !acceptance.contains("## AC-2\n");
    if review.starts_with("CHANGES") {
        Some(RoundResult::Changes)
    } else if acceptance.contains("Result: FAIL") {
        Some(RoundResult::FailedCriterion)
    } else if !human_missing {
        Some(RoundResult::Clean)
    } else {
        // Once the human has answered, the round waits for the result to be recorded.
        folder::human_answer(state, round)
            .is_none()
            .then_some(RoundResult::WaitsForHumanAction)
    }
}

fn rounds(snapshot: &TaskSnapshot, target: &State, state: &mut State) -> Result<(), String> {
    let numbers: BTreeSet<usize> = snapshot
        .files
        .keys()
        .filter_map(|name| {
            let rest = name.strip_prefix("review/round-")?;
            rest.split_once('/')?.0.parse().ok()
        })
        .collect();
    let last = numbers.len();
    for (round, found) in (1..).zip(numbers) {
        if round != found {
            return Err(format!("round {found} without round {round}"));
        }
        let folder = format!("review/round-{round}");
        let has = |name: &str| snapshot.files.contains_key(&format!("{folder}/{name}"));
        state.open_round(if has("review-human.md") {
            RoundKind::Human
        } else if has("drift.md") {
            RoundKind::Drift
        } else {
            RoundKind::Automatic
        });
        let acceptance = text(snapshot, &format!("{folder}/acceptance.md"));
        let mut result = acceptance.and_then(|content| result(snapshot, state, round, content));
        // A clean round that waits for no answer has the files of a round that does. No rule reads
        // which of the two it is once the round is not the latest, or its results are outdated.
        let clean = target.rounds().get(round - 1).is_some_and(|held| {
            held.result == Some(RoundResult::Clean) && (round < last || held.acceptance_outdated)
        });
        if clean && result == Some(RoundResult::WaitsForHumanAction) {
            result = Some(RoundResult::Clean);
        }
        state.change_latest_round(|latest| {
            latest.result = result;
            latest.spec_copy_exists = has("spec-before.md");
            latest.spec_check_passed = has("spec-check.md");
            latest.acceptance_outdated =
                acceptance.is_some_and(|content| content.contains(OUTDATED_CLAIM));
        });
    }
    Ok(())
}

/// The state of the files. What is not in a file is taken from `target`: the human budget, the
/// handled findings, an empty round folder, and, without `verification.md`, the kind of its
/// criteria.
pub fn read_back(snapshot: &TaskSnapshot, target: &State) -> Result<State, String> {
    let has_human_action = text(snapshot, "verification.md")
        .map_or(target.has_human_action_criterion, |content| {
            content.contains("Method: human-action")
        });
    let mut state = State::new(target.human_steps_left, has_human_action);
    let intent = text(snapshot, "intent.md");
    let spec = text(snapshot, "spec.md");
    (state.intent, state.intent_has_question) = document(intent);
    (state.spec, state.spec_has_question) = document(spec);
    for (gate, upstream) in [(Gate::Intent, intent), (Gate::Spec, spec)] {
        let prefix = match gate {
            Gate::Intent => "returns/intent-",
            Gate::Spec => "returns/spec-",
        };
        let count = snapshot
            .files
            .keys()
            .filter(|name| name.starts_with(prefix))
            .count();
        let line: usize = upstream
            .and_then(|content| number(content, "Return"))
            .unwrap_or(0);
        if line > count {
            return Err(format!("{prefix}{line}.md is named but not there"));
        }
        (0..line).for_each(|_| state.add_return(gate));
        state.write_return_line(gate);
        (line..count).for_each(|_| state.add_return(gate));
    }
    let build = text(snapshot, "build.md");
    state.build_ready = snapshot.files.contains_key("plan.md");
    state.build_has_question = build.is_some_and(asks);
    state.rework_marks = build
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix("## Rework after round ")?.parse().ok())
        .fold(0, |marks, round| marks | bit(round));
    state.decision = text(snapshot, "decision.md").and_then(|content| {
        let verdict = if content.starts_with("APPROVE") {
            Verdict::Approve
        } else {
            Verdict::Escalate
        };
        Some((verdict, number(content, "Round")?))
    });
    if let Some(content) = text(snapshot, "needs-human.md") {
        entries(content, &mut state)?;
    }
    state.handover = match text(snapshot, "handover.md") {
        None => Handover::Missing,
        Some(content) if value(content, "Completed").is_some() => Handover::Completed,
        Some(content) => Handover::Partial(number(content, "Round").unwrap_or(0)),
    };
    state.cancelled = snapshot.files.contains_key("cancel.md");
    rounds(snapshot, target, &mut state)?;
    state.empty_round_folder = target.empty_round_folder;
    state.handled = target.handled;
    Ok(state)
}
