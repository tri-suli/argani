//! What an action needs to know of the review rounds of a task.

use crate::home::{Project, TaskSnapshot};

use super::task::{Outcome, Task};

#[derive(Default)]
pub(crate) struct Rounds {
    /// The largest round, 0 before the first one.
    pub(crate) last: u32,
    /// Whether a round has all of its reviews and results.
    pub(crate) reviewed: bool,
}

pub(crate) fn rounds(snapshot: &TaskSnapshot, project: &Project) -> Rounds {
    let task = Task::new(&snapshot.files, project);
    let last = task.last_round();
    Rounds {
        last,
        reviewed: (1..=last).any(|round| task.outcome(round) != Outcome::Incomplete),
    }
}
