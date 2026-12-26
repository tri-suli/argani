//! `cargo xtask check`: preparation steps, then the stages in their fixed order.

use std::ffi::OsStr;
use std::io::Write;
use std::path::Path;
use std::time::Instant;

use crate::process::Toolbox;
use crate::sample_projects;
use crate::structure;
use crate::{dependencies, end_to_end, plugin_validation, product, rust_tests, traceability};

pub const EXIT_PASSED: u8 = 0;
pub const EXIT_FAILED: u8 = 1;
pub const EXIT_CANNOT_RUN: u8 = 2;

const STAGES: [&str; 11] = [
    "structure",
    "format",
    "clippy",
    "typescript",
    "dependencies",
    "rust-tests",
    "office-tests",
    "build",
    "plugin-validation",
    "end-to-end-tests",
    "traceability",
];
const NODE_PACKAGE_STAGES: [&str; 4] = ["typescript", "office-tests", "build", "end-to-end-tests"];
const BROWSER_STAGE: &str = "end-to-end-tests";
/// The stages whose tests work with the sample projects.
const SAMPLE_PROJECT_STAGES: [&str; 2] = ["rust-tests", "end-to-end-tests"];
const TOOL_VERSIONS: &str = include_str!("../data/tool-versions.toml");
const DEFERRED_CHECKS: &str = include_str!("../data/deferred-checks.toml");

/// A development tool whose version is checked before the first stage that uses it.
pub(crate) struct Tool {
    pub name: &'static str,
    pub version_command: &'static [&'static str],
    pub stages: &'static [&'static str],
}

const TOOLS: [Tool; 5] = [
    Tool {
        name: "rustc",
        version_command: &["rustc", "--version"],
        stages: &[
            "format",
            "clippy",
            "dependencies",
            "rust-tests",
            "build",
            "plugin-validation",
            "end-to-end-tests",
        ],
    },
    Tool {
        name: "node",
        version_command: &["node", "--version"],
        stages: &[
            "typescript",
            "dependencies",
            "office-tests",
            "build",
            "end-to-end-tests",
        ],
    },
    Tool {
        name: "cargo-deny",
        version_command: &["cargo-deny", "--version"],
        stages: &["dependencies"],
    },
    Tool {
        name: "cargo-llvm-cov",
        version_command: &["cargo", "llvm-cov", "--version"],
        stages: &["rust-tests"],
    },
    Tool {
        name: "claude-code",
        version_command: &["claude", "--version"],
        stages: &["plugin-validation"],
    },
];

/// The repository root is two levels above the `xtask` crate that Cargo is running. It is read at run
/// time: checkouts that share a target directory also share the built program.
pub fn repository_root(manifest_directory: Option<&OsStr>) -> Option<&Path> {
    Path::new(manifest_directory?).ancestors().nth(2)
}

pub fn run(root: &Path, only: Option<&str>, tools: &mut dyn Toolbox, out: &mut dyn Write) -> u8 {
    // A closed output pipe must not change the exit code, so write errors are ignored.
    let mut say = |line: String| {
        let _ = writeln!(out, "{line}");
        let _ = out.flush();
    };
    let stages: Vec<&str> = match only {
        None => STAGES.to_vec(),
        Some(name) => match STAGES.iter().find(|stage| **stage == name) {
            Some(stage) => vec![stage],
            None => {
                say(format!(
                    "check: unknown stage '{name}'; use one of {}",
                    STAGES.join(", ")
                ));
                return EXIT_CANNOT_RUN;
            }
        },
    };
    if tools
        .capture(root, &["git", "rev-parse", "--show-toplevel"])
        .is_none()
    {
        say(
            "structure: not a git repository; run the check inside a clone of the repository"
                .into(),
        );
        return EXIT_CANNOT_RUN;
    }
    let samples = root.join("sample-projects");
    let before = stages
        .iter()
        .any(|stage| SAMPLE_PROJECT_STAGES.contains(stage))
        .then(|| sample_projects::snapshot(&samples));
    if let Err(message) = prepare(root, &stages, tools, &mut say) {
        say(message);
        return EXIT_CANNOT_RUN;
    }
    let mut failed = None;
    for stage in stages {
        let started = Instant::now();
        let passed = run_stage(root, stage, tools, &mut say);
        let result = if passed { "passed" } else { "failed" };
        say(format!(
            "{stage}: {result} in {:.1} s",
            started.elapsed().as_secs_f64()
        ));
        if !passed {
            failed = Some(stage);
            break;
        }
    }
    let changed = before.map_or_else(Vec::new, |before| {
        sample_projects::changed(&before, &sample_projects::snapshot(&samples))
    });
    for path in &changed {
        say(format!(
            "check: the tests changed 'sample-projects/{}'; they must work on a temporary copy",
            path.display()
        ));
    }
    if let Some(stage) = failed {
        say(format!("check failed at stage '{stage}'"));
    } else if !changed.is_empty() {
        say("check failed: the sample projects are not as they were before the tests".into());
    } else {
        say("check passed".into());
        return EXIT_PASSED;
    }
    EXIT_FAILED
}

fn prepare(
    root: &Path,
    stages: &[&str],
    tools: &mut dyn Toolbox,
    say: &mut impl FnMut(String),
) -> Result<(), String> {
    let source = root.join("src");
    let used = |wanted: &[&str]| stages.iter().any(|stage| wanted.contains(stage));
    for tool in TOOLS.iter().filter(|tool| used(tool.stages)) {
        check_version(&source, tool, tools)?;
    }
    if used(&NODE_PACKAGE_STAGES) {
        if !source.join("package.json").exists() {
            say("check: preparation step 'npm ci' skipped; src/package.json does not exist".into());
        } else if !tools.run(&source, &["npm", "ci"]) {
            return Err("check: preparation step 'npm ci' failed; run 'npm ci' in src/ and fix the error it prints".into());
        }
    }
    if stages.contains(&BROWSER_STAGE) && !browser_installed(&source, tools) {
        return Err("check: Playwright browser is not installed; run 'npx playwright install --only-shell chromium' in src/".into());
    }
    Ok(())
}

fn expected_version(tool: &str) -> Option<String> {
    // rustc is pinned by the toolchain file, the other tools by the data file.
    let (text, keys) = if tool == "rustc" {
        (
            include_str!("../../../rust-toolchain.toml"),
            ["toolchain", "channel"].as_slice(),
        )
    } else {
        (TOOL_VERSIONS, std::slice::from_ref(&tool))
    };
    let table: toml::Table = toml::from_str(text).ok()?;
    let mut value = table.get(*keys.first()?)?;
    for key in keys.iter().skip(1) {
        value = value.get(key)?;
    }
    value.as_str().map(str::to_owned)
}

pub(crate) fn check_version(
    source: &Path,
    tool: &Tool,
    tools: &mut dyn Toolbox,
) -> Result<(), String> {
    let name = tool.name;
    let missing = || {
        format!(
            "check: required tool '{name}' is not installed; install the version listed in src/xtask/data/tool-versions.toml"
        )
    };
    let output = tools
        .capture(source, tool.version_command)
        .ok_or_else(missing)?;
    let found = output
        .split_whitespace()
        .map(|word| word.trim_start_matches('v'))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .ok_or_else(missing)?;
    let expected = expected_version(name).ok_or_else(missing)?;
    // Node.js is pinned to major and minor only.
    let matches =
        found == expected || (name == "node" && found.starts_with(&format!("{expected}.")));
    if matches {
        Ok(())
    } else {
        Err(format!(
            "check: tool '{name}' is version '{found}' but '{expected}' is required; install '{expected}' or update src/xtask/data/tool-versions.toml"
        ))
    }
}

/// Every install location that a dry run of the installer names must exist.
fn browser_installed(source: &Path, tools: &mut dyn Toolbox) -> bool {
    let command = [
        "npx",
        "--no-install",
        "playwright",
        "install",
        "--dry-run",
        "--only-shell",
        "chromium",
    ];
    tools.capture(source, &command).is_some_and(|report| {
        let mut locations = report
            .lines()
            .filter_map(|line| line.trim().strip_prefix("Install location:"))
            .map(|path| Path::new(path.trim()))
            .peekable();
        locations.peek().is_some() && locations.all(Path::is_dir)
    })
}

fn run_stage(
    root: &Path,
    stage: &str,
    tools: &mut dyn Toolbox,
    say: &mut impl FnMut(String),
) -> bool {
    let source = root.join("src");
    for line in deferred(stage) {
        say(line);
    }
    match stage {
        "structure" => {
            let violations = structure::check(root);
            let passed = violations.is_empty();
            violations.into_iter().for_each(say);
            passed
        }
        "format" => tools.run(&source, &["cargo", "fmt", "--check"]),
        "clippy" => clippy(&source, tools),
        "typescript" => {
            if source.join("tsconfig.json").exists() {
                tools.run(&source, &["npx", "--no-install", "tsc", "--noEmit"])
            } else {
                say(
                    "typescript: src/tsconfig.json does not exist; add the frontend configuration"
                        .into(),
                );
                false
            }
        }
        "dependencies" => dependencies::check(root, tools, say),
        "rust-tests" => rust_tests::check(root, tools, say),
        "office-tests" => tools.run(&source, &["npx", "--no-install", "vitest", "run"]),
        "build" => product::check(root, tools, say),
        "plugin-validation" => plugin_validation::check(root, tools, say),
        "end-to-end-tests" => end_to_end::check(root, tools, say),
        "traceability" => traceability::stage(root, tools, say),
        _ => {
            say(format!("check: stage '{stage}' is not implemented yet"));
            false
        }
    }
}

/// One line per part of `stage` that no check covers yet.
fn deferred(stage: &str) -> Vec<String> {
    let table: toml::Table = toml::from_str(DEFERRED_CHECKS).unwrap_or_default();
    let items = table.get("deferred").and_then(toml::Value::as_array);
    items
        .into_iter()
        .flatten()
        .filter(|item| item.get("stage").and_then(toml::Value::as_str) == Some(stage))
        .filter_map(|item| {
            let phase = item.get("phase")?.as_integer()?;
            let check = item.get("check")?.as_str()?;
            Some(format!(
                "{stage}: not checked before release phase {phase}: {check}"
            ))
        })
        .collect()
}

fn clippy(source: &Path, tools: &mut dyn Toolbox) -> bool {
    let strict = ["--locked", "--", "-D", "warnings"];
    let mut all = vec!["cargo", "clippy", "--workspace", "--all-targets"];
    all.extend(strict);
    if !tools.run(source, &all) {
        return false;
    }
    // Cargo rejects a `--test` that names no target, so only the declared ones are passed.
    let manifest = std::fs::read_to_string(source.join("Cargo.toml")).unwrap_or_default();
    let declared = structure::test_target_names(&manifest);
    let mut separate = vec!["cargo", "clippy", "--package", "argani"];
    for (name, _) in structure::SEPARATE_TARGETS {
        if declared.iter().any(|target| target == name) {
            separate.extend(["--test", name]);
        }
    }
    if separate.len() == 4 {
        return true;
    }
    separate.extend(strict);
    tools.run(source, &separate)
}

#[cfg(test)]
pub mod tests;
