//! `argani rating classify`: classifies the reasons of a rating.

use crate::cli::answer::Answer;
use crate::cli::call::Call;

pub fn run(call: &Call) -> Answer {
    call.not_built()
}
