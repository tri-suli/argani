//! `cargo xtask nightly`: the parts of the nightly suite whose subject exists.

use std::fs;
use std::io::Write;
use std::path::Path;

use serde_json::Value;

use crate::check::{self, EXIT_CANNOT_RUN, EXIT_FAILED, EXIT_PASSED};
use crate::fuzzing;
use crate::process::Toolbox;
use crate::stage_model;

const TOOL_VERSIONS: &str = include_str!("../data/tool-versions.toml");
const WINDOWS_TARGET: &str = "x86_64-pc-windows-msvc";
/// Label of the issues that the suite files for its failures.
const LABEL: &str = "ci-failure";

/// What failed in a part: each gets an issue of its own.
pub(crate) struct Failure {
    pub subject: String,
    /// What brought the failure about, when the part can tell.
    pub cause: Option<String>,
}

/// Takes a failure as soon as it is known, so that a run that is cancelled later has reported it.
pub(crate) type Report<'a> = dyn FnMut(Failure, &mut dyn Toolbox, &mut dyn Write) + 'a;

#[derive(Clone, Copy)]
enum Part {
    DependencyAudit,
    BranchCoverage,
    WindowsBuild,
    Models,
    Fuzzing,
    Concurrency,
}

const PARTS: [(&str, Part); 6] = [
    ("dependency-audit", Part::DependencyAudit),
    ("branch-coverage", Part::BranchCoverage),
    ("windows-build", Part::WindowsBuild),
    ("models", Part::Models),
    ("fuzzing", Part::Fuzzing),
    ("concurrency", Part::Concurrency),
];
/// Parts of the suite whose subject does not exist yet, with the release phase that brings it.
const NOT_YET: [(&str, u8, &str); 1] = [("office-load", 5, "office load of NFR-OFC-004")];

/// `issues` turns on the issue of each failed part, and names the log that the issue links to.
/// `group`, such as `2/3`, runs only that share of the fuzz targets.
pub fn run(
    root: &Path,
    only: Option<&str>,
    group: Option<&str>,
    issues: Option<&str>,
    tools: &mut dyn Toolbox,
    out: &mut dyn Write,
) -> u8 {
    let selected: Vec<_> = PARTS
        .into_iter()
        .filter(|(name, _)| only.is_none_or(|wanted| wanted == *name))
        .collect();
    let missing: Vec<_> = NOT_YET
        .into_iter()
        .filter(|(name, _, _)| only.is_none_or(|wanted| wanted == *name))
        .collect();
    if selected.is_empty() && missing.is_empty() {
        let names: Vec<&str> = PARTS
            .iter()
            .map(|(name, _)| *name)
            .chain(NOT_YET.iter().map(|(name, _, _)| *name))
            .collect();
        let _ = writeln!(
            out,
            "nightly: unknown part; use one of {}",
            names.join(", ")
        );
        return EXIT_CANNOT_RUN;
    }
    for (name, phase, subject) in &missing {
        let _ = writeln!(
            out,
            "nightly: {name}: not available before release phase {phase}: {subject}"
        );
    }
    if selected.is_empty() {
        return EXIT_CANNOT_RUN;
    }
    let Some(group) = group.map_or(Some(fuzzing::EVERY_TARGET), fuzzing::group) else {
        let _ = writeln!(
            out,
            "nightly: give '--group <n>/<of>' with n from 1 to the number of groups"
        );
        return EXIT_CANNOT_RUN;
    };
    // Every part runs, so that one failure does not hide the result of another.
    let mut code = EXIT_PASSED;
    for (name, part) in selected {
        let mut passed = true;
        let mut failed = |failure: Failure, tools: &mut dyn Toolbox, out: &mut dyn Write| {
            passed = false;
            if let Some(log) = issues
                && file_issue(root, name, &failure, log, tools).is_none()
            {
                let _ = writeln!(
                    out,
                    "nightly: the issue for '{}' was not filed; check that 'gh' is signed in and that the label '{LABEL}' exists",
                    failure.subject
                );
            }
        };
        run_part(root, part, group, tools, out, &mut failed);
        let result = if passed { "passed" } else { "failed" };
        let _ = writeln!(out, "nightly: {name}: {result}");
        if !passed {
            code = EXIT_FAILED;
        }
    }
    code
}

/// Opens the issue of a failure, or adds to the one that is open; `None` when `gh` does not.
fn file_issue(
    root: &Path,
    part: &str,
    failure: &Failure,
    log: &str,
    tools: &mut dyn Toolbox,
) -> Option<()> {
    let title = format!("nightly: {} failed", failure.subject);
    let commit = tools.capture(root, &["git", "rev-parse", "HEAD"])?;
    let mut body = format!(
        "`cargo xtask nightly --part {part}` failed on commit {}.\n\nLog: {log}",
        commit.trim()
    );
    if let Some(cause) = &failure.cause {
        let cause = without_local_paths(root, cause);
        // Tildes, because the input of a fuzz target may hold backticks.
        body = format!("{body}\n\n~~~~~~text\n{cause}\n~~~~~~");
    }
    let list = [
        "gh",
        "issue",
        "list",
        "--label",
        LABEL,
        "--state",
        "open",
        "--limit",
        "200",
        "--json",
        "number,title",
    ];
    let open: Vec<Value> = serde_json::from_str(&tools.capture(root, &list)?).ok()?;
    // The titles are compared here, because the search of GitHub also finds similar ones.
    let existing = open
        .iter()
        .find(|issue| issue["title"] == title.as_str())
        .and_then(|issue| issue["number"].as_u64())
        .map(|number| number.to_string());
    let command = match &existing {
        Some(number) => vec!["gh", "issue", "comment", number, "--body", &body],
        None => vec![
            "gh", "issue", "create", "--label", LABEL, "--title", &title, "--body", &body,
        ],
    };
    tools.run(root, &command).then_some(())
}

/// `text` as others may read it: compilers print whole paths, which may hold the name of a user.
fn without_local_paths(root: &Path, text: &str) -> String {
    let text = text.replace(&root.display().to_string(), ".");
    match std::env::home_dir() {
        Some(home) if home.components().count() > 1 => {
            text.replace(&home.display().to_string(), "~")
        }
        _ => text,
    }
}

fn run_part(
    root: &Path,
    part: Part,
    group: (usize, usize),
    tools: &mut dyn Toolbox,
    out: &mut dyn Write,
    failed: &mut Report,
) {
    let source = root.join("src");
    let (subject, passed) = match part {
        // Advisories appear without any change of the code, so the stage runs again every night.
        Part::DependencyAudit => (
            "dependency-audit",
            check::run(root, Some("dependencies"), tools, out) == EXIT_PASSED,
        ),
        // Watched, not gated: branch coverage needs the nightly compiler.
        Part::BranchCoverage => {
            let toolchain = nightly_toolchain();
            let command = ["rustup", "run", &toolchain, "cargo", "llvm-cov"];
            let passed = tools.run(
                &source,
                // The tasks of this repository are not product code, and some need clippy and rustfmt.
                &[
                    &command[..],
                    &["--workspace", "--exclude", "xtask", "--branch", "--locked"],
                ]
                .concat(),
            );
            if !passed {
                let _ = writeln!(
                    out,
                    "nightly: if the toolchain is missing, run 'rustup toolchain install {toolchain} --component llvm-tools'"
                );
            }
            ("branch-coverage", passed)
        }
        // Compiles the product only; no test runs on Windows.
        Part::WindowsBuild => {
            let command = ["cargo", "check", "--locked", "--target", WINDOWS_TARGET];
            let passed = tools.run(&source, &command);
            if !passed {
                let _ = writeln!(
                    out,
                    "nightly: if the target is missing, run 'rustup target add {WINDOWS_TARGET}'"
                );
            }
            ("windows-build", passed)
        }
        Part::Models => {
            let options = ["--human-steps", "3", "--conformance-steps", "2"];
            let passed = stage_model::run(root, &options, tools, out) == EXIT_PASSED;
            if !passed {
                let failure = Failure {
                    subject: "models".to_owned(),
                    cause: fs::read_to_string(root.join(stage_model::REPORT)).ok(),
                };
                failed(failure, tools, out);
            }
            return;
        }
        Part::Fuzzing => {
            return fuzzing::run(root, &nightly_toolchain(), group, tools, out, failed);
        }
        // The full loads are the ignored tests of the two packages.
        Part::Concurrency => {
            let test = ["cargo", "test", "--locked", "--package"];
            let processes = [
                "argani",
                "--test",
                "concurrency",
                "--",
                "--ignored",
                "--show-output",
            ];
            let long = [
                "argani-core",
                "--lib",
                "long_commands",
                "--",
                "--ignored",
                "--show-output",
            ];
            // Both run, so that one failure does not hide the other.
            let first = tools.run(&source, &[&test[..], &processes].concat());
            let second = tools.run(&source, &[&test[..], &long].concat());
            ("concurrency", first && second)
        }
    };
    if !passed {
        let failure = Failure {
            subject: subject.to_owned(),
            cause: None,
        };
        failed(failure, tools, out);
    }
}

/// The toolchain name; an unreadable data file leaves a name that `rustup` rejects.
fn nightly_toolchain() -> String {
    let table: toml::Table = toml::from_str(TOOL_VERSIONS).unwrap_or_default();
    let name = table.get("nightly").and_then(toml::Value::as_str);
    name.unwrap_or("nightly-unpinned").to_owned()
}

#[cfg(test)]
mod tests;
