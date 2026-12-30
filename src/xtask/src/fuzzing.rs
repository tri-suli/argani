//! The fuzzing part of the nightly suite: every target of `src/tests/server/fuzz/`, one after the
//! other within its group (PRD-14 FR-QAS-023, NFR-QAS-005).

use std::collections::BTreeSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

use crate::check::{self, Tool};
use crate::nightly::{Failure, Report};
use crate::process::Toolbox;

/// From the folder `src/`.
const FUZZ: &str = "tests/server/fuzz";
const FIXTURES: &str = "tests/server/fixtures";
/// The wall time of each target, 1 second for one input, and 512 MB of memory. The wall time leaves
/// room for `LEAST_CPU_SECONDS` on a runner that does not give the target a whole CPU.
const LIMITS: [&str; 3] = ["-max_total_time=1000", "-timeout=1", "-rss_limit_mb=512"];
/// NFR-QAS-005 asks for 15 minutes; the rest is for `cargo fuzz` itself, which is measured with it.
const LEAST_CPU_SECONDS: f64 = 910.0;
/// Runs the command after the file name, and leaves the CPU time of the command in the file.
const TIMED: &str = r#""$@"; code=$?; times >"$0"; exit "$code""#;
/// From the folder `src/`.
const CPU_TIME: &str = "target/fuzz-cpu-time.txt";
const CARGO_FUZZ: Tool = Tool {
    name: "cargo-fuzz",
    version_command: &["cargo", "fuzz", "--version"],
    stages: &[],
};

/// The readers of PRD-14 FR-QAS-023 whose code does not exist yet, with the release phase that brings
/// it. The part prints them, so that a pass is not read as covering them. Remove an item in the change
/// that adds its target.
const NOT_YET: [(u8, &str); 2] = [
    (
        4,
        "the Claude Code settings and '.mcp.json' (PRD-09 FR-ARC-026)",
    ),
    (5, "the body of an office write request"),
];
/// The group of a run that is not shared out.
pub const EVERY_TARGET: (usize, usize) = (1, 1);
/// How much of a failed build an issue quotes.
const QUOTED_LINES: usize = 40;

/// The longest input that an issue quotes; a longer one is named and kept by the workflow.
const QUOTED_INPUT: usize = 2048;

/// `2/3` is the second of three groups.
pub fn group(text: &str) -> Option<(usize, usize)> {
    let (number, total) = text.split_once('/')?;
    let (number, total) = (number.parse().ok()?, total.parse().ok()?);
    (1..=total).contains(&number).then_some((number, total))
}

/// Reports each target that failed when it has, or the part when no target could run.
pub(crate) fn run(
    root: &Path,
    toolchain: &str,
    (number, total): (usize, usize),
    tools: &mut dyn Toolbox,
    out: &mut dyn Write,
    failed: &mut Report,
) {
    let source = root.join("src");
    for (phase, reader) in NOT_YET {
        let _ = writeln!(
            out,
            "nightly: fuzzing: no target before release phase {phase}: {reader}"
        );
    }
    let targets = check::check_version(&source, &CARGO_FUZZ, tools).and_then(|()| {
        targets(&source)
            .filter(|targets| !targets.is_empty())
            .ok_or_else(|| format!("no fuzz target in src/{FUZZ}/Cargo.toml"))
    });
    let targets = match targets {
        Ok(targets) => targets,
        Err(message) => {
            let _ = writeln!(out, "nightly: {message}");
            let failure = Failure {
                subject: "fuzzing".to_owned(),
                cause: Some(message),
            };
            return failed(failure, tools, out);
        }
    };
    // Every target runs, so that one finding does not hide another.
    let mut build_reported = false;
    for target in targets.iter().skip(number - 1).step_by(total) {
        let (subject, cause) = match fuzz(&source, toolchain, target, tools, out) {
            Ok(()) => continue,
            Err(Broken::Build(_)) if build_reported => continue,
            Err(Broken::Build(cause)) => {
                build_reported = true;
                ("fuzzing build".to_owned(), cause)
            }
            Err(Broken::Run(cause)) => (format!("fuzzing {target}"), cause),
        };
        let failure = Failure {
            subject,
            cause: Some(cause),
        };
        failed(failure, tools, out);
    }
}

/// Why a target failed.
enum Broken {
    /// Mostly code that the targets share, so that one issue stands for all of them; the log names
    /// each.
    Build(String),
    Run(String),
}

/// Builds and runs one target.
fn fuzz(
    source: &Path,
    toolchain: &str,
    target: &str,
    tools: &mut dyn Toolbox,
    out: &mut dyn Write,
) -> Result<(), Broken> {
    // New inputs go to the first folder; the second holds the seeds and is only read.
    let corpus = format!("{FUZZ}/corpus/{target}");
    let kind = target.trim_end_matches("_parser").replace('_', "-");
    let seeds = format!("{FIXTURES}/{kind}");
    if !source.join(&seeds).is_dir() || fs::create_dir_all(source.join(&corpus)).is_err() {
        let message = format!("needs the seed folder src/{seeds} and the folder src/{corpus}");
        let _ = writeln!(out, "nightly: {target}: {message}");
        return Err(Broken::Run(message));
    }
    let cargo_fuzz = ["rustup", "run", toolchain, "cargo", "fuzz"];
    // Built on its own, so that a target that does not compile is not taken for a finding.
    let build = [&cargo_fuzz[..], &["build", "--fuzz-dir", FUZZ, target]].concat();
    let built = tools.output(source, &build);
    if built.as_ref().is_none_or(|built| built.code != Some(0)) {
        let errors = built.map_or_else(String::new, |built| built.stderr);
        let lines: Vec<&str> = errors.lines().collect();
        let last = lines[lines.len().saturating_sub(QUOTED_LINES)..].join("\n");
        let _ = writeln!(out, "{errors}\nnightly: {target}: did not build");
        return Err(Broken::Build(format!(
            "The target {target} did not build.\n{last}"
        )));
    }
    let artifacts = source.join(FUZZ).join("artifacts").join(target);
    let before = files(&artifacts);
    let arguments = ["run", "--fuzz-dir", FUZZ, target, &corpus, &seeds, "--"];
    let file = source.join(CPU_TIME);
    // The time of the target before must not stand for this one.
    let _ = fs::create_dir_all(source.join("target")).and_then(|()| fs::remove_file(&file));
    let timed = ["sh", "-c", TIMED, CPU_TIME];
    let command = [&timed[..], &cargo_fuzz, &arguments, &LIMITS].concat();
    if tools.run(source, &command) {
        return enough_cpu_time(&file, target, out);
    }
    let inputs: Vec<String> = files(&artifacts)
        .difference(&before)
        .map(|file| quoted(file))
        .collect();
    if inputs.is_empty() {
        let _ = writeln!(out, "nightly: {target}: failed without an input");
        return Err(Broken::Run(
            "The run failed without leaving an input; the log says why.".to_owned(),
        ));
    }
    let _ = writeln!(
        out,
        "nightly: {target}: failed; the input is in src/{FUZZ}/artifacts/{target}/"
    );
    Err(Broken::Run(inputs.join("\n")))
}

/// Prints the CPU time of a target without a finding, and refuses one that got too little of it.
fn enough_cpu_time(file: &Path, target: &str, out: &mut dyn Write) -> Result<(), Broken> {
    let used = fs::read_to_string(file)
        .ok()
        .and_then(|times| cpu_seconds(&times));
    let message = match used {
        Some(used) if used >= LEAST_CPU_SECONDS => {
            let _ = writeln!(out, "nightly: {target}: {used:.0} s of CPU time");
            return Ok(());
        }
        Some(used) => {
            format!("{used:.0} s of CPU time, at least {LEAST_CPU_SECONDS} s are needed")
        }
        None => "the CPU time could not be read".to_owned(),
    };
    let _ = writeln!(out, "nightly: {target}: {message}");
    Err(Broken::Run(format!("No finding, but {message}.")))
}

/// The user and system time of the children in the output of `times`: the second line, such as
/// `15m2.5s 0m1.25s`.
fn cpu_seconds(times: &str) -> Option<f64> {
    times
        .lines()
        .nth(1)?
        .split_whitespace()
        .map(|time| {
            let (minutes, seconds) = time.strip_suffix('s')?.split_once('m')?;
            Some(minutes.parse::<f64>().ok()? * 60.0 + seconds.parse::<f64>().ok()?)
        })
        .sum()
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
        _ => format!("Input {name}, kept in an artifact 'fuzz-failures-*' of the workflow run."),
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
