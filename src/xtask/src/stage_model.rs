//! `cargo xtask stage-model`: the abstract model of the stage table (PRD-14 FR-QAS-006), run as the
//! `stage_model` test target.

use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;

use crate::check::{EXIT_CANNOT_RUN, EXIT_FAILED, EXIT_PASSED};
use crate::process::Toolbox;

/// The largest budget of human steps that the model supports.
const MAXIMUM_HUMAN_STEPS: u8 = 3;

pub fn run(root: &Path, options: &[&str], tools: &mut dyn Toolbox, out: &mut dyn Write) -> u8 {
    let budget = match options {
        ["--human-steps", number] => number
            .parse::<u8>()
            .ok()
            .filter(|steps| *steps <= MAXIMUM_HUMAN_STEPS)
            .map(|_| *number),
        _ => None,
    };
    let Some(budget) = budget else {
        // A closed output pipe must not change the exit code, so write errors are ignored.
        let _ = if options.contains(&"--conformance-steps") {
            writeln!(
                out,
                "stage-model: '--conformance-steps' is not supported yet, because the conformance test does not exist; run 'cargo xtask stage-model --human-steps <n>'"
            )
        } else {
            writeln!(
                out,
                "stage-model: give '--human-steps <n>' with n from 0 to {MAXIMUM_HUMAN_STEPS}"
            )
        };
        return EXIT_CANNOT_RUN;
    };
    // The limits of NFR-QAS-003 are for a release build.
    let command = [
        "cargo",
        "test",
        "--release",
        "--package",
        "argani",
        "--test",
        "stage_model",
        "--locked",
        "--",
        "--nocapture",
    ];
    let variables = [("ARGANI_STAGE_MODEL_HUMAN_STEPS", OsStr::new(budget))];
    if tools.run_with(&root.join("src"), &command, &variables) {
        EXIT_PASSED
    } else {
        EXIT_FAILED
    }
}

#[cfg(test)]
mod tests;
