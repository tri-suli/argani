//! `cargo xtask stage-model`: the abstract model of the stage table (PRD-14 FR-QAS-006), run as the
//! `stage_model` test target, then the conformance of the implementation with it (FR-QAS-007), run
//! as `stage_conformance`.

use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::path::Path;

use crate::check::{EXIT_CANNOT_RUN, EXIT_FAILED, EXIT_PASSED};
use crate::process::Toolbox;

/// The largest budget of human steps that the model supports.
const MAXIMUM_HUMAN_STEPS: u8 = 3;
/// Where a failed run says why, such as the path of steps of a broken property.
pub const REPORT: &str = "src/target/stage-model-failure.txt";

/// The budgets of `--human-steps <n>` and, when it is given, of `--conformance-steps <m>`.
fn budgets<'a>(options: &[&'a str]) -> Option<(&'a str, Option<&'a str>)> {
    let budget = |number: &str| {
        number
            .parse::<u8>()
            .is_ok_and(|steps| steps <= MAXIMUM_HUMAN_STEPS)
    };
    match options {
        ["--human-steps", model] if budget(model) => Some((model, None)),
        ["--human-steps", model, "--conformance-steps", conformance]
            if budget(model) && budget(conformance) =>
        {
            Some((model, Some(conformance)))
        }
        _ => None,
    }
}

pub fn run(root: &Path, options: &[&str], tools: &mut dyn Toolbox, out: &mut dyn Write) -> u8 {
    let Some((model, conformance)) = budgets(options) else {
        // A closed output pipe must not change the exit code, so write errors are ignored.
        let _ = writeln!(
            out,
            "stage-model: give '--human-steps <n>' and optionally '--conformance-steps <m>', with n and m from 0 to {MAXIMUM_HUMAN_STEPS}"
        );
        return EXIT_CANNOT_RUN;
    };
    let report = root.join(REPORT);
    // The report of an earlier run would be taken for this one.
    let _ = fs::remove_file(&report);
    let report = ("ARGANI_STAGE_MODEL_REPORT", report.as_os_str());
    // The limits of NFR-QAS-003 are for a release build.
    let mut test = |target, variables: &[(&str, &OsStr)]| {
        let command = [
            "cargo",
            "test",
            "--release",
            "--package",
            "argani",
            "--test",
            target,
            "--locked",
            "--",
            "--nocapture",
        ];
        tools.run_with(&root.join("src"), &command, variables)
    };
    let mut passed = test(
        "stage_model",
        &[
            ("ARGANI_STAGE_MODEL_HUMAN_STEPS", OsStr::new(model)),
            report,
        ],
    );
    if let Some(conformance) = conformance {
        passed = passed
            && test(
                "stage_conformance",
                &[
                    (
                        "ARGANI_STAGE_MODEL_CONFORMANCE_STEPS",
                        OsStr::new(conformance),
                    ),
                    report,
                    // The `-crash` variants stop actions through the test interface.
                    ("CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS", OsStr::new("true")),
                ],
            );
    }
    if passed { EXIT_PASSED } else { EXIT_FAILED }
}

#[cfg(test)]
mod tests;
