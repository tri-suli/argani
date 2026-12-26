//! The properties of PRD-14 section 10.4.2. P-1 holds by construction in an abstract model, so the
//! conformance test proves it on the binary.

use std::collections::{HashSet, VecDeque};
use std::fmt;

use super::explore::Graph;
use super::state::{Condition, Document, GATES, Handover, Rules, Stage, State};
use super::steps::{ANSWERS, Answer, Step, answered, steps};

/// The most rounds that may be opened without a human step (P-8).
const ROUNDS_WITHOUT_HUMAN: u8 = 4;

/// A broken property, with the steps from a new task that show it.
pub struct Violation {
    pub property: &'static str,
    /// For a property of a step, the path ends with that step.
    pub path: Vec<Step>,
    /// The steps that lead back to the end of `path`, for P-4.
    pub cycle: Vec<Step>,
}

impl fmt::Display for Violation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let names = |steps: &[Step]| {
            let names: Vec<String> = steps.iter().map(Step::to_string).collect();
            names.join(", ")
        };
        write!(
            formatter,
            "{} broken after: {}",
            self.property,
            if self.path.is_empty() {
                "a new task".to_owned()
            } else {
                names(&self.path)
            }
        )?;
        if !self.cycle.is_empty() {
            write!(formatter, "; then the cycle: {}", names(&self.cycle))?;
        }
        Ok(())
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
        if let Some((property, step)) = broken_in(state, rules) {
            let mut path = graph.path_to(index);
            path.extend(step);
            return Err(Violation {
                property,
                path,
                cycle: Vec::new(),
            });
        }
    }
    Ok(bounds)
}

/// The properties that one state and its steps show, with the step that breaks a property of a step.
fn broken_in(state: &State, rules: Rules) -> Option<(&'static str, Option<Step>)> {
    let stage = state.stage(rules);
    let found = steps(state, rules);
    let round = state.latest_round_number();
    let has = |wanted: &[Step]| found.iter().any(|(step, _)| wanted.contains(step));

    if stage == Stage::Error {
        return Some(("P-2 (a state of a valid flow derives 'error')", None));
    }
    // Only an entry that is already open may wait for a human who has no step left.
    let waits_without_budget =
        stage == Stage::NeedsHuman && state.human_steps_left == 0 && state.open_entry().is_some();
    let entry_is_missing = stage == Stage::NeedsHuman && state.open_entry().is_none();
    if !matches!(stage, Stage::Done | Stage::Cancelled) && found.is_empty() && !waits_without_budget
        || entry_is_missing && !has(&[Step::SyncEntry])
    {
        return Some(("P-3 (stuck state)", None));
    }
    if stage == Stage::NeedsIntentFix && state.spec != Document::Missing {
        return Some(("P-5 (rule 6a applies while spec.md exists)", None));
    }
    if stage == Stage::NeedsSpecFix && (round > 0 || state.build_ready) {
        return Some(("P-5 (rule 9a applies after the first Build or round)", None));
    }
    for (step, next) in &found {
        let wanted = match step {
            Step::ReviseIntent => Stage::NeedsIntake,
            Step::ReviseSpec => Stage::NeedsSpec,
            _ => continue,
        };
        if next.stage(rules) != wanted {
            return Some(("P-6 (stage after revise)", Some(*step)));
        }
    }
    if !third_return_waits(state, stage, &found) {
        return Some(("P-7 (a third return goes on without a human)", None));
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
        if let Some(answer) = ANSWERS
            .iter()
            .find(|answer| answered(state, **answer).is_some() != accepted.contains(answer))
        {
            return Some((
                "P-9 (an answer outside the table of the entry changes the state)",
                Some(Step::Answer(*answer)),
            ));
        }
    }
    if stage == Stage::NeedsSpecCheck
        && state.unhandled_findings() != state.findings().before(round).without(state.handled)
    {
        return Some(("P-10 (list of unhandled findings)", None));
    }
    if state.build_has_question
        && !state.has_answered(Condition::BuildQuestion, round as u8)
        && has(&[Step::Build, Step::ReworkBuild])
    {
        return Some((
            "P-11 (build applies an answer that this round does not have)",
            None,
        ));
    }
    if stage == Stage::NeedsHandover && state.handover == Handover::FromEarlierRevision(round as u8)
    {
        return Some(("handover steps of an earlier revision skipped", None));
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
            || number < 3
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
                    OPEN => return Err(shortest_cycle(graph, rules)),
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
    let limits = [
        ("P-8 (rounds opened without a human)", ROUNDS_WITHOUT_HUMAN),
        // A third return may be written; it then waits for a human.
        ("P-7 (returns written without a human)", 3),
        ("P-7 (returns written without a human)", 3),
    ];
    for (kind, (property, limit)) in limits.into_iter().enumerate() {
        // The shortest path to a state plus the shortest run without a human from it that goes over
        // the limit. States are numbered by the length of their path.
        let mut shortest: Option<Vec<Step>> = None;
        for start in (0..count).filter(|index| longest[*index][kind] > limit) {
            let mut path = graph.path_to(start);
            if shortest
                .as_ref()
                .is_some_and(|best| path.len() >= best.len())
            {
                break;
            }
            let run = shortest_walk(
                start,
                0_u8,
                |index| graph.free_successors(index),
                |added, from, to| added + measure(to)[kind].saturating_sub(measure(from)[kind]),
                |_, added| added > limit,
            );
            path.extend(run.iter().flat_map(|run| steps_along(graph, rules, run)));
            if shortest.as_ref().is_none_or(|best| path.len() < best.len()) {
                shortest = Some(path);
            }
        }
        if let Some(path) = shortest {
            return Err(Violation {
                property,
                path,
                cycle: Vec::new(),
            });
        }
    }
    Ok(bounds)
}

/// P-4: the cycle that the fewest steps from a new task reach.
fn shortest_cycle(graph: &Graph, rules: Rules) -> Violation {
    let cycle = (0..graph.states.len()).find_map(|start| {
        shortest_walk(
            start,
            (),
            |index| graph.free_successors(index),
            |(), _, _| (),
            |to, ()| to == start,
        )
    });
    let cycle = cycle.unwrap_or_default();
    Violation {
        property: "P-4 (cycle without a human step)",
        path: graph.path_to(cycle.first().copied().unwrap_or_default()),
        cycle: steps_along(graph, rules, &cycle),
    }
}

/// The states of the shortest walk from `start` whose last step satisfies `done`; `add` carries a
/// value along the walk. A state is walked through once, `done` is asked at every step.
pub fn shortest_walk<'a, T: Copy>(
    start: usize,
    value: T,
    successors: impl Fn(usize) -> &'a [u32],
    add: impl Fn(T, usize, usize) -> T,
    done: impl Fn(usize, T) -> bool,
) -> Option<Vec<usize>> {
    // Each entry is a state, its value, and the entry it was reached from.
    let mut reached = vec![(start, value, 0)];
    let mut seen = HashSet::from([start]);
    let mut queue = VecDeque::from([0]);
    while let Some(entry) = queue.pop_front() {
        let (from, value, _) = reached[entry];
        for &to in successors(from) {
            let to = to as usize;
            let value = add(value, from, to);
            if done(to, value) {
                let mut walk = vec![to];
                let mut at = entry;
                while at != 0 {
                    walk.push(reached[at].0);
                    at = reached[at].2;
                }
                walk.push(start);
                walk.reverse();
                return Some(walk);
            }
            if seen.insert(to) {
                queue.push_back(reached.len());
                reached.push((to, value, entry));
            }
        }
    }
    None
}

/// The steps that lead through `walk`.
fn steps_along(graph: &Graph, rules: Rules, walk: &[usize]) -> Vec<Step> {
    walk.windows(2)
        .filter_map(|pair| {
            steps(&graph.states[pair[0]], rules)
                .into_iter()
                .find(|(_, next)| *next == graph.states[pair[1]])
                .map(|(step, _)| step)
        })
        .collect()
}
