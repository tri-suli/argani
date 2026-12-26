//! The properties of PRD-14 section 10.4.2. P-1 holds by construction in an abstract model, so the
//! conformance test proves it on the binary.

use std::fmt;

use super::explore::Graph;
use super::state::{
    Condition, Document, GATES, Handover, RETURNS_WITHOUT_HUMAN, Rules, Stage, State,
};
use super::steps::{ANSWERS, Answer, Step, answered, steps};

/// The most rounds that may be opened without a human step (P-8).
const ROUNDS_WITHOUT_HUMAN: u8 = 4;

/// A broken property, with the steps from a new task that show it.
pub struct Violation {
    pub property: &'static str,
    pub path: Vec<Step>,
}

impl fmt::Display for Violation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path: Vec<String> = self.path.iter().map(Step::to_string).collect();
        write!(
            formatter,
            "{} broken after: {}",
            self.property,
            path.join(", ")
        )
    }
}

/// The most that any state can add without a human step.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Bounds {
    pub rounds: u8,
    pub intent_returns: u8,
    pub spec_returns: u8,
}

pub fn verify(graph: &Graph, rules: Rules) -> Result<Bounds, Violation> {
    let bounds = paths_without_human(graph, rules)?;
    for (index, state) in graph.states.iter().enumerate() {
        if let Some(property) = broken_in(state, rules) {
            return Err(Violation {
                property,
                path: graph.path_to(index),
            });
        }
    }
    Ok(bounds)
}

/// The properties that one state and its steps show.
fn broken_in(state: &State, rules: Rules) -> Option<&'static str> {
    let stage = state.stage(rules);
    let found = steps(state, rules);
    let round = state.latest_round_number();
    let has = |wanted: &[Step]| found.iter().any(|(step, _)| wanted.contains(step));

    if stage == Stage::Error {
        return Some("P-2 (a state of a valid flow derives 'error')");
    }
    let waits_without_budget = stage == Stage::NeedsHuman && state.human_steps_left == 0;
    if !matches!(stage, Stage::Done | Stage::Cancelled) && found.is_empty() && !waits_without_budget
    {
        return Some("P-3 (stuck state)");
    }
    if stage == Stage::NeedsIntentFix && state.spec != Document::Missing {
        return Some("P-5 (rule 6a applies while spec.md exists)");
    }
    if stage == Stage::NeedsSpecFix && (round > 0 || state.build_ready) {
        return Some("P-5 (rule 9a applies after the first Build or round)");
    }
    for (step, next) in &found {
        let wanted = match step {
            Step::ReviseIntent => Stage::NeedsIntake,
            Step::ReviseSpec => Stage::NeedsSpec,
            _ => continue,
        };
        if next.stage(rules) != wanted {
            return Some("P-6 (stage after revise)");
        }
    }
    if !third_return_waits(state, stage, &found) {
        return Some("P-7 (a third return goes on without a human)");
    }
    if let Some(entry) = state.open_entry()
        && state.human_steps_left > 0
    {
        let accepted: &[Answer] = match entry.condition {
            Condition::IntentQuestion
            | Condition::SpecQuestion
            | Condition::BuildQuestion
            | Condition::DecisionQuestion => &[Answer::Text, Answer::Cancel],
            Condition::BadRound | Condition::SecondDrift | Condition::ReturnsUsedUp(_) => {
                &[Answer::Note, Answer::Cancel]
            }
            Condition::HumanAction => &[Answer::CriterionResults, Answer::Cancel],
            Condition::UncertainHandover => &[Answer::Done, Answer::Retry, Answer::Cancel],
        };
        if ANSWERS
            .iter()
            .any(|answer| answered(state, *answer).is_some() != accepted.contains(answer))
        {
            return Some("P-9 (an answer outside the table of the entry changes the state)");
        }
    }
    if stage == Stage::NeedsSpecCheck
        && state.unhandled_findings() != state.findings().before(round).without(state.handled)
    {
        return Some("P-10 (list of unhandled findings)");
    }
    if state.build_has_question
        && !state.has_answered(Condition::BuildQuestion, round as u8)
        && has(&[Step::Build, Step::ReworkBuild])
    {
        return Some("P-11 (build applies an answer that this round does not have)");
    }
    if stage == Stage::NeedsHandover && state.handover == Handover::FromEarlierRevision(round as u8)
    {
        return Some("handover steps of an earlier revision skipped");
    }
    None
}

/// P-7: until its entry is answered, a third return waits in Needs human. Apart from `revise`, the
/// only step is the entry, then its note or `CANCEL`.
fn third_return_waits(state: &State, stage: Stage, found: &[(Step, State)]) -> bool {
    GATES.into_iter().all(|gate| {
        let number = state.returns(gate);
        let condition = Condition::ReturnsUsedUp(gate);
        if !state.return_is_open(gate)
            || number <= RETURNS_WITHOUT_HUMAN
            || state.has_answered(condition, number)
            || state.cancelled
        {
            return true;
        }
        let wanted: &[Step] = if !state.has_entry(condition, number) {
            &[Step::SyncEntry]
        } else if state.human_steps_left > 0 {
            &[Step::Answer(Answer::Note), Step::Answer(Answer::Cancel)]
        } else {
            &[]
        };
        stage == Stage::NeedsHuman
            && found
                .iter()
                .map(|(step, _)| *step)
                .filter(|step| !step.is_revise())
                .eq(wanted.iter().copied())
    })
}

/// P-4, P-8, and the bound of P-7: the longest paths over the steps that are not human.
fn paths_without_human(graph: &Graph, rules: Rules) -> Result<Bounds, Violation> {
    const NEW: u8 = 0;
    const OPEN: u8 = 1;
    const CLOSED: u8 = 2;
    let count = graph.states.len();
    let measure = |index: usize| {
        let state = &graph.states[index];
        let [intent, spec] = GATES.map(|gate| state.returns(gate));
        [state.latest_round_number() as u8, intent, spec]
    };
    let mut color = vec![NEW; count];
    let mut longest = vec![[0_u8; 3]; count];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    for root in 0..count {
        if color[root] != NEW {
            continue;
        }
        color[root] = OPEN;
        stack.push((root, 0));
        while let Some((index, cursor)) = stack.last_mut() {
            let index = *index;
            if let Some(&next) = graph.free_successors(index).get(*cursor) {
                *cursor += 1;
                let next = next as usize;
                match color[next] {
                    NEW => {
                        color[next] = OPEN;
                        stack.push((next, 0));
                    }
                    OPEN => {
                        return Err(Violation {
                            property: "P-4 (cycle without a human step)",
                            path: graph.path_to(next),
                        });
                    }
                    _ => {}
                }
                continue;
            }
            let here = measure(index);
            for &next in graph.free_successors(index) {
                let next = next as usize;
                let there = measure(next);
                for kind in 0..3 {
                    let added = longest[next][kind] + there[kind].saturating_sub(here[kind]);
                    longest[index][kind] = longest[index][kind].max(added);
                }
            }
            color[index] = CLOSED;
            stack.pop();
        }
    }
    let most = |kind: usize| longest.iter().map(|values| values[kind]).max().unwrap_or(0);
    let bounds = Bounds {
        rounds: most(0),
        intent_returns: most(1),
        spec_returns: most(2),
    };
    // A third return may be written; it then waits for a human.
    let limits = [
        ("P-8 (rounds opened without a human)", ROUNDS_WITHOUT_HUMAN),
        (
            "P-7 (returns written without a human)",
            RETURNS_WITHOUT_HUMAN + 1,
        ),
        (
            "P-7 (returns written without a human)",
            RETURNS_WITHOUT_HUMAN + 1,
        ),
    ];
    for (kind, (property, limit)) in limits.into_iter().enumerate() {
        if let Some(start) = (0..count).find(|index| longest[*index][kind] > limit) {
            // The shortest path to the state, then the longest path from it.
            let mut path = graph.path_to(start);
            let mut index = start;
            while longest[index][kind] > 0 {
                let here = measure(index)[kind];
                let Some(next) = graph.free_successors(index).iter().find(|next| {
                    let next = **next as usize;
                    longest[next][kind] + measure(next)[kind].saturating_sub(here)
                        == longest[index][kind]
                }) else {
                    break;
                };
                let next = *next as usize;
                let step = steps(&graph.states[index], rules)
                    .into_iter()
                    .find(|(_, state)| *state == graph.states[next]);
                path.extend(step.map(|(step, _)| step));
                index = next;
            }
            return Err(Violation { property, path });
        }
    }
    Ok(bounds)
}
