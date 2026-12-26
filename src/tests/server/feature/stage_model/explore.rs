//! Breadth-first exploration of the states that a new task reaches. It knows no property, so that
//! the conformance test can walk the same states.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::hash::{DefaultHasher, Hash, Hasher};

use super::state::{Rules, State};
use super::steps::{Step, steps};

/// States with more live rounds than this are not explored.
pub const ROUND_BOUND: usize = 7;

/// The explored states, numbered in the order of the exploration, which starts at state 0.
pub struct Graph {
    pub states: Vec<State>,
    /// Per state, the state and step it was first reached by.
    parents: Vec<(u32, Step)>,
    /// The targets of the steps that are not human, of all states in state order.
    free_targets: Vec<u32>,
    /// Per state, where its targets start in `free_targets`; one more entry closes the last state.
    free_starts: Vec<u32>,
}

impl Graph {
    pub fn free_successors(&self, index: usize) -> &[u32] {
        &self.free_targets[self.free_starts[index] as usize..self.free_starts[index + 1] as usize]
    }

    /// The shortest path of steps from the new task to a state.
    pub fn path_to(&self, mut index: usize) -> Vec<Step> {
        let mut path = Vec::new();
        while index != 0 {
            let (parent, step) = self.parents[index];
            path.push(step);
            index = parent as usize;
        }
        path.reverse();
        path
    }
}

pub fn explore(start: State, rules: Rules) -> Graph {
    let mut graph = Graph {
        states: vec![start],
        parents: vec![(0, Step::Intake)],
        free_targets: Vec::new(),
        free_starts: vec![0],
    };
    // The states themselves are stored once, in the graph: a slot is a hash, moved on by one while
    // another state holds it.
    let mut seen = HashMap::from([(hash(&start), 0_u32)]);
    let mut index = 0;
    while index < graph.states.len() {
        let state = graph.states[index];
        for (step, next) in steps(&state, rules) {
            if next.latest_round_number() > ROUND_BOUND {
                continue;
            }
            let mut slot = hash(&next);
            let target = loop {
                match seen.entry(slot) {
                    Entry::Vacant(vacant) => {
                        let target = *vacant.insert(graph.states.len() as u32);
                        graph.states.push(next);
                        graph.parents.push((index as u32, step));
                        break target;
                    }
                    Entry::Occupied(found) if graph.states[*found.get() as usize] == next => {
                        break *found.get();
                    }
                    Entry::Occupied(_) => slot = slot.wrapping_add(1),
                }
            };
            if !step.is_human() {
                graph.free_targets.push(target);
            }
        }
        graph.free_starts.push(graph.free_targets.len() as u32);
        index += 1;
    }
    graph
}

fn hash(state: &State) -> u64 {
    let mut hasher = DefaultHasher::new();
    state.hash(&mut hasher);
    hasher.finish()
}
