//! `argani task wait`: waits for the answer of the human.

use crate::cli::answer::Answer;
use crate::cli::call::Call;

pub fn run(call: &Call) -> Answer {
    call.not_built()
}
