//! `cargo xtask check`: preparation steps, then the stages in their fixed order.

use std::io::Write;
use std::path::Path;
use std::time::Instant;

use crate::process::Toolbox;
use crate::structure;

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
const TOOL_VERSIONS: &str = include_str!("../data/tool-versions.toml");

/// A development tool whose version is checked before the first stage that uses it.
struct Tool {
    name: &'static str,
    version_command: &'static [&'static str],
    stages: &'static [&'static str],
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
            "end-to-end-tests",
        ],
    },
    Tool {
        name: "node",
        version_command: &["node", "--version"],
        stages: &NODE_PACKAGE_STAGES,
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
    if let Err(message) = prepare(root, &stages, tools, &mut say) {
        say(message);
        return EXIT_CANNOT_RUN;
    }
    for stage in stages {
        let started = Instant::now();
        let passed = run_stage(root, stage, tools, &mut say);
        let result = if passed { "passed" } else { "failed" };
        say(format!(
            "{stage}: {result} in {:.1} s",
            started.elapsed().as_secs_f64()
        ));
        if !passed {
            say(format!("check failed at stage '{stage}'"));
            return EXIT_FAILED;
        }
    }
    say("check passed".into());
    EXIT_PASSED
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

fn check_version(source: &Path, tool: &Tool, tools: &mut dyn Toolbox) -> Result<(), String> {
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
        _ => {
            say(format!("check: stage '{stage}' is not implemented yet"));
            false
        }
    }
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
mod tests;
