//! The fuzzing part of the nightly suite: every target of `src/tests/server/fuzz/`, one after the
//! other (PRD-14 FR-QAS-023, NFR-QAS-005).

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::check::{self, Tool};
use crate::nightly::Failure;
use crate::process::Toolbox;

/// From the folder `src/`.
const FUZZ: &str = "tests/server/fuzz";
const FIXTURES: &str = "tests/server/fixtures";
/// 15 minutes for each target, 1 second for one input, and 512 MB of memory.
/// shortcut: the targets run one after the other, so 24 of them fill the 6 hours of one hosted
/// workflow run; split them over several runs before that.
const LIMITS: [&str; 3] = ["-max_total_time=900", "-timeout=1", "-rss_limit_mb=512"];
const CARGO_FUZZ: Tool = Tool {
    name: "cargo-fuzz",
    version_command: &["cargo", "fuzz", "--version"],
    stages: &[],
};

/// The longest input that an issue quotes; a longer one is named and kept by the workflow.
const QUOTED_INPUT: usize = 2048;

/// One failure for each target that failed, or one for the part when no target could run.
pub(crate) fn run(
    root: &Path,
    toolchain: &str,
    tools: &mut dyn Toolbox,
    out: &mut dyn Write,
) -> Vec<Failure> {
    let source = root.join("src");
    let stopped = |out: &mut dyn Write, message: String| {
        let _ = writeln!(out, "nightly: {message}");
        vec![Failure {
            subject: "fuzzing".to_owned(),
            cause: Some(message),
        }]
    };
    if let Err(message) = check::check_version(&source, &CARGO_FUZZ, tools) {
        return stopped(out, message);
    }
    let targets = match targets(&source) {
        Some(targets) if !targets.is_empty() => targets,
        _ => return stopped(out, format!("no fuzz target in src/{FUZZ}/Cargo.toml")),
    };
    // Every target runs, so that one finding does not hide another.
    let mut failures = Vec::new();
    for target in &targets {
        // New inputs go to the first folder; the second holds the seeds and is only read.
        let corpus = format!("{FUZZ}/corpus/{target}");
        let kind = target.trim_end_matches("_parser").replace('_', "-");
        let seeds = format!("{FIXTURES}/{kind}");
        let artifacts = source.join(FUZZ).join("artifacts").join(target);
        let cause = if !source.join(&seeds).is_dir()
            || fs::create_dir_all(source.join(&corpus)).is_err()
        {
            let message = format!("needs the seed folder src/{seeds} and the folder src/{corpus}");
            let _ = writeln!(out, "nightly: {target}: {message}");
            Some(message)
        } else {
            let command = [
                "rustup",
                "run",
                toolchain,
                "cargo",
                "fuzz",
                "run",
                "--fuzz-dir",
                FUZZ,
                target,
                &corpus,
                &seeds,
                "--",
            ];
            let before = files(&artifacts);
            if tools.run(&source, &[&command[..], &LIMITS].concat()) {
                continue;
            }
            let _ = writeln!(
                out,
                "nightly: {target}: failed; the input is in src/{FUZZ}/artifacts/{target}/"
            );
            let new: Vec<String> = files(&artifacts)
                .difference(&before)
                .map(|file| quoted(file))
                .collect();
            (!new.is_empty()).then(|| new.join("\n"))
        };
        failures.push(Failure {
            subject: format!("fuzzing {target}"),
            cause,
        });
    }
    failures
}

fn files(folder: &Path) -> BTreeSet<PathBuf> {
    let entries = fs::read_dir(folder).into_iter().flatten();
    entries.flatten().map(|entry| entry.path()).collect()
}

/// The input of a finding, with every byte that is not printable ASCII escaped.
fn quoted(file: &Path) -> String {
    let name = file.file_name().unwrap_or_default().to_string_lossy();
    match fs::read(file) {
        Ok(input) if input.len() <= QUOTED_INPUT => {
            format!("Input {name}: {}", input.escape_ascii())
        }
        _ => format!("Input {name}, kept in the artifact 'fuzz-failures' of the workflow run."),
    }
}

/// The `[[bin]]` names of the fuzz workspace.
fn targets(source: &Path) -> Option<Vec<String>> {
    let manifest = fs::read_to_string(source.join(FUZZ).join("Cargo.toml")).ok()?;
    let manifest: toml::Table = toml::from_str(&manifest).ok()?;
    let binaries = manifest.get("bin")?.as_array()?;
    binaries
        .iter()
        .map(|binary| binary.get("name")?.as_str().map(str::to_owned))
        .collect()
}
