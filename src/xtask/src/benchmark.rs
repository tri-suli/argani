//! `cargo xtask benchmark`: the performance targets of the release binary, and the closing gate.
//! One sample is one new process, timed with the monotonic clock; percentiles are nearest-rank.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use crate::check::{EXIT_CANNOT_RUN, EXIT_FAILED, EXIT_PASSED};
use crate::process::Toolbox;
use crate::product::{self, Kind, Workspace};

/// Calls before the measured ones, and measured calls, where a requirement names no other numbers.
const WARMUP: usize = 50;
const SAMPLES: usize = 1000;
/// NFR-DST-003: what the launcher may add to the p95 of a call, in milliseconds.
const LAUNCHER_LIMIT: u64 = 10;
/// FR-TEC-015 AC 4: the harness measures a command that sleeps 5 ms, and its p95 has these bounds.
const CALIBRATION: &str = "sleep 0.005";
const CALIBRATION_BOUNDS: (u64, u64) = (5, 15);
/// Targets whose subject does not exist yet, with the release phase that brings it.
const NOT_MEASURED: [(&str, u8, &str); 14] = [
    ("NFR-ARC-001", 3, "start cost of the binary"),
    ("NFR-ART-002", 3, "artifact checker and stage derivation"),
    ("NFR-BRD-001", 3, "board"),
    ("NFR-HOK-001", 3, "hooks"),
    ("NFR-TEC-002", 3, "start cost of the chosen crates"),
    ("NFR-AGT-001", 4, "hooks with recorded Claude Code input"),
    ("NFR-FAC-001", 4, "factory step actions"),
    ("NFR-DST-004", 4, "check of the installed copy"),
    ("NFR-OFC-001", 5, "office server"),
    ("NFR-OFC-007", 5, "virtual office rendering"),
    ("NFR-OFC-008", 5, "virtual office rendering"),
    ("NFR-UXF-009", 5, "answer sent from the office"),
    ("NFR-RAI-004", 6, "rating"),
    ("NFR-OVR-003", 8, "whole hook budget"),
];
/// The targets that the workflow measures; the gate expects a result for each of them.
const GATE_TARGETS: [&str; 2] = ["x86_64-unknown-linux-musl", "aarch64-apple-darwin"];

struct Summary {
    count: usize,
    p50: Duration,
    p95: Duration,
    p99: Duration,
    maximum: Duration,
}

impl Summary {
    /// `samples` must not be empty.
    fn of(samples: &[Duration]) -> Self {
        let mut sorted = samples.to_vec();
        sorted.sort_unstable();
        // Nearest rank: the smallest sample with at least `percent` of the samples at or below it.
        let rank = |percent: usize| sorted[(percent * sorted.len()).div_ceil(100) - 1];
        Self {
            count: sorted.len(),
            p50: rank(50),
            p95: rank(95),
            p99: rank(99),
            maximum: rank(100),
        }
    }
}

/// Starts one new process and waits for it; `None` when it cannot be started or fails.
pub fn time_process(directory: &Path, command: &[&str]) -> Option<Duration> {
    let (program, arguments) = command.split_first()?;
    let mut process = Command::new(program);
    process
        .args(arguments)
        .current_dir(directory)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let started = Instant::now();
    let status = process.status().ok()?;
    let elapsed = started.elapsed();
    status.success().then_some(elapsed)
}

/// Builds the release binary, measures it, and leaves the report in the target directory.
pub fn run(
    root: &Path,
    attempt: Option<&str>,
    tools: &mut dyn Toolbox,
    time: &mut dyn FnMut(&Path, &[&str]) -> Option<Duration>,
    out: &mut dyn Write,
) -> u8 {
    let mut report = String::new();
    let mut say = |line: String| {
        // A closed output pipe must not change the exit code, so write errors are ignored.
        let _ = writeln!(out, "{line}");
        report.push_str(&line);
        report.push('\n');
    };
    let read = Workspace::read(&root.join("src"), tools);
    let (Some(target), Some(workspace)) = (product::local_target(), read) else {
        say("benchmark: this platform is not a release target or 'cargo metadata' failed".into());
        return EXIT_CANNOT_RUN;
    };
    let folder = workspace.target_directory.join("benchmark");
    let file = folder.join("report.txt");
    // A report of an earlier run must not pass for the report of this one.
    match std::fs::remove_file(&file) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            say(format!(
                "benchmark: cannot remove '{}': {error}",
                file.display()
            ));
            return EXIT_CANNOT_RUN;
        }
        _ => {}
    }
    let built = product::command(root, Kind::Distribution, tools);
    if built != EXIT_PASSED {
        return built;
    }
    let (launcher, binary) = match package(root, &folder, &workspace, target) {
        Ok(paths) => paths,
        Err(message) => {
            say(message);
            return EXIT_CANNOT_RUN;
        }
    };
    say("benchmark report".into());
    // The workflow names the second run, so that the report records it.
    if let Some(attempt) = attempt {
        say(format!("run: {attempt}"));
    }
    say(machine(root, tools));
    say(format!(
        "load average at start: {}",
        load_average(root, tools)
    ));
    say(format!(
        "binary: release distribution build for {target}, version {}",
        workspace.version
    ));
    // Both are measured and reported, whatever the first one says.
    let launcher_passed = launcher_cost(&folder, &launcher, &binary, time, &mut say);
    let calibration_passed = calibration(&folder, time, &mut say);
    say(format!(
        "load average at end: {}",
        load_average(root, tools)
    ));
    for (requirement, phase, subject) in NOT_MEASURED {
        say(format!(
            "{requirement}: not measured before release phase {phase}: {subject}"
        ));
    }
    if let Err(error) = std::fs::write(&file, report) {
        let _ = writeln!(out, "benchmark: cannot write '{}': {error}", file.display());
        return EXIT_CANNOT_RUN;
    }
    if launcher_passed && calibration_passed {
        EXIT_PASSED
    } else {
        EXIT_FAILED
    }
}

/// Lays the binary and the launcher out as the plugin package does.
fn package(
    root: &Path,
    folder: &Path,
    workspace: &Workspace,
    target: &str,
) -> Result<(PathBuf, PathBuf), String> {
    let native = folder.join("package/native");
    let launcher = native.join("argani");
    let binary = native.join(target).join("argani");
    product::copy(&root.join("src/launcher/argani.sh"), &launcher)?;
    product::copy(&workspace.binary(Kind::Distribution), &binary)?;
    Ok((launcher, binary))
}

/// NFR-DST-003: the p95 of a call through the launcher against the p95 of a direct call.
fn launcher_cost(
    folder: &Path,
    launcher: &Path,
    binary: &Path,
    time: &mut dyn FnMut(&Path, &[&str]) -> Option<Duration>,
    say: &mut impl FnMut(String),
) -> bool {
    let launcher = launcher.display().to_string();
    let binary = binary.display().to_string();
    let operations = [
        (
            "argani --version (direct)",
            vec![binary.as_str(), "--version"],
        ),
        (
            "argani --version (launcher)",
            vec!["sh", launcher.as_str(), "--version"],
        ),
    ];
    let Some(summaries) = measure(folder, &operations, time, say) else {
        return false;
    };
    let [direct, through] = [&summaries[0], &summaries[1]];
    let passed = through.p95.saturating_sub(direct.p95) <= Duration::from_millis(LAUNCHER_LIMIT);
    say(format!(
        "NFR-DST-003: launcher p95 minus direct p95 is {:.3} ms, target at most {LAUNCHER_LIMIT} ms: {}",
        milliseconds(through.p95) - milliseconds(direct.p95),
        if passed { "passed" } else { "failed" }
    ));
    passed
}

/// Whether the harness itself measures what it should, on this machine.
fn calibration(
    folder: &Path,
    time: &mut dyn FnMut(&Path, &[&str]) -> Option<Duration>,
    say: &mut impl FnMut(String),
) -> bool {
    let operations = [(CALIBRATION, CALIBRATION.split(' ').collect())];
    let Some(summaries) = measure(folder, &operations, time, say) else {
        return false;
    };
    let (lowest, highest) = CALIBRATION_BOUNDS;
    let bounds = Duration::from_millis(lowest)..=Duration::from_millis(highest);
    let passed = bounds.contains(&summaries[0].p95);
    say(format!(
        "FR-TEC-015 AC 4: p95 of '{CALIBRATION}' is {:.3} ms, between {lowest} and {highest} ms: {}",
        milliseconds(summaries[0].p95),
        if passed { "passed" } else { "failed" }
    ));
    passed
}

fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// Takes the samples of the operations in turns, so that a change in the load of the machine hits all
/// of them alike, and reports one table row for each; `None` when a call does not succeed.
fn measure(
    folder: &Path,
    operations: &[(&str, Vec<&str>)],
    time: &mut dyn FnMut(&Path, &[&str]) -> Option<Duration>,
    say: &mut impl FnMut(String),
) -> Option<Vec<Summary>> {
    let mut samples = vec![Vec::new(); operations.len()];
    for call in 0..WARMUP + SAMPLES {
        for ((name, command), taken) in operations.iter().zip(&mut samples) {
            let Some(elapsed) = time(folder, command) else {
                say(format!(
                    "benchmark: '{name}' did not succeed; run '{}' and fix the error it prints",
                    command.join(" ")
                ));
                return None;
            };
            if call >= WARMUP {
                taken.push(elapsed);
            }
        }
    }
    say(format!(
        "warmup calls not counted: {WARMUP}; times in milliseconds"
    ));
    say(format!(
        "{:<32}{:>8}{:>10}{:>10}{:>10}{:>10}",
        "operation", "samples", "p50", "p95", "p99", "maximum"
    ));
    let summaries: Vec<Summary> = samples.iter().map(|taken| Summary::of(taken)).collect();
    for ((name, _), summary) in operations.iter().zip(&summaries) {
        say(format!(
            "{name:<32}{:>8}{:>10.3}{:>10.3}{:>10.3}{:>10.3}",
            summary.count,
            milliseconds(summary.p50),
            milliseconds(summary.p95),
            milliseconds(summary.p99),
            milliseconds(summary.maximum)
        ));
    }
    Some(summaries)
}

fn machine(root: &Path, tools: &mut dyn Toolbox) -> String {
    let processors = std::thread::available_parallelism().map_or(0, usize::from);
    let (model, memory) = if cfg!(target_os = "macos") {
        let mut read = |name| tools.capture(root, &["sysctl", "-n", name]);
        (
            read("machdep.cpu.brand_string"),
            read("hw.memsize").and_then(|bytes| bytes.trim().parse::<u64>().ok()),
        )
    } else {
        let field = |file, name| {
            let text = std::fs::read_to_string(file).ok()?;
            let line = text.lines().find(|line| line.starts_with(name))?;
            Some(line.split_once(':')?.1.trim().to_owned())
        };
        (
            field("/proc/cpuinfo", "model name"),
            field("/proc/meminfo", "MemTotal").and_then(|size| {
                let kibibytes = size.split_whitespace().next()?.parse::<u64>().ok()?;
                Some(kibibytes * 1024)
            }),
        )
    };
    format!(
        "machine: {} {}, {processors} CPUs, {}, {} MiB memory",
        std::env::consts::OS,
        std::env::consts::ARCH,
        model.as_deref().map_or("unknown CPU", str::trim),
        memory.map_or_else(|| "unknown".into(), |bytes| (bytes / 1_048_576).to_string()),
    )
}

/// The load tells a reader how much other work the machine did while it measured.
fn load_average(root: &Path, tools: &mut dyn Toolbox) -> String {
    let text = if cfg!(target_os = "macos") {
        tools.capture(root, &["sysctl", "-n", "vm.loadavg"])
    } else {
        std::fs::read_to_string("/proc/loadavg").ok()
    };
    text.map_or_else(|| "unknown".into(), |text| text.trim().to_owned())
}

/// The closing job: every target must have passed its first run or its second one. Each result is
/// `<target>=<first>,<second>` with the results that the workflow reports for the two jobs.
pub fn gate(results: &[&str], out: &mut dyn Write) -> u8 {
    let mut passed = true;
    for target in GATE_TARGETS {
        let found = results
            .iter()
            .find_map(|result| result.strip_prefix(target)?.strip_prefix('='))
            .unwrap_or_default();
        let verdict = match found.split_once(',') {
            Some(("success", _)) => "passed on the first run",
            Some(("failure", "success")) => "passed only on the second run",
            _ => {
                passed = false;
                "failed"
            }
        };
        let _ = writeln!(out, "benchmark: {target}: {verdict} ({found})");
    }
    if passed { EXIT_PASSED } else { EXIT_FAILED }
}

#[cfg(test)]
mod tests;
