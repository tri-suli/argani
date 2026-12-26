//! `argani task report-handover-step`: records a handover result.

use crate::cli::answer::Answer;
use crate::cli::call::Call;

pub fn run(call: &Call) -> Answer {
    call.not_built()
}
