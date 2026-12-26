//! `argani project propose`: proposes a configuration.

use crate::cli::answer::Answer;
use crate::cli::call::Call;

pub fn run(call: &Call) -> Answer {
    call.not_built()
}
