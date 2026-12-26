//! The fuzzing part of the nightly suite: every target of `src/tests/server/fuzz/`, one after the
//! other (PRD-14 FR-QAS-023, NFR-QAS-005).

use std::fs;
use std::io::Write;
use std::path::Path;

use crate::check::{self, Tool};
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

pub fn run(root: &Path, toolchain: &str, tools: &mut dyn Toolbox, out: &mut dyn Write) -> bool {
    let source = root.join("src");
    if let Err(message) = check::check_version(&source, &CARGO_FUZZ, tools) {
        let _ = writeln!(out, "nightly: {message}");
        return false;
    }
    let targets = match targets(&source) {
        Some(targets) if !targets.is_empty() => targets,
        _ => {
            let _ = writeln!(out, "nightly: no fuzz target in src/{FUZZ}/Cargo.toml");
            return false;
        }
    };
    // Every target runs, so that one finding does not hide another.
    let mut passed = true;
    for target in &targets {
        // New inputs go to the first folder; the second holds the seeds and is only read.
        let corpus = format!("{FUZZ}/corpus/{target}");
        let kind = target.trim_end_matches("_parser").replace('_', "-");
        let seeds = format!("{FIXTURES}/{kind}");
        if !source.join(&seeds).is_dir() || fs::create_dir_all(source.join(&corpus)).is_err() {
            let _ = writeln!(
                out,
                "nightly: {target}: needs the seed folder src/{seeds} and the folder src/{corpus}"
            );
            passed = false;
            continue;
        }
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
        if !tools.run(&source, &[&command[..], &LIMITS].concat()) {
            let _ = writeln!(
                out,
                "nightly: {target}: failed; the input is in src/{FUZZ}/artifacts/{target}/"
            );
            passed = false;
        }
    }
    passed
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
