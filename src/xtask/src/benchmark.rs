//! `cargo xtask benchmark`: the performance targets of the release binary, and the closing gate.
//! One sample is one new process, timed with the monotonic clock; percentiles are nearest-rank.

mod call;
mod data;
mod operation;
mod requirements;
#[cfg(test)]
mod testing;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::check::{EXIT_CANNOT_RUN, EXIT_FAILED, EXIT_PASSED};
use crate::process::Toolbox;
use crate::product::{self, Kind, Workspace};

pub use call::time_process;
use call::{Call, Outcome};
use operation::{Counts, Expected, Operation, Time, measure, milliseconds};
use requirements::{Scale, Setup};

/// NFR-DST-003: what the launcher may add to the p95 of a call, in milliseconds.
const LAUNCHER_LIMIT: u64 = 10;
/// FR-TEC-015 AC 4: the harness measures a command that sleeps 5 ms, and its p95 has these bounds.
const CALIBRATION: &str = "sleep 0.005";
const CALIBRATION_BOUNDS: (u64, u64) = (5, 15);
/// How long to wait at most for the other work of the machine to end, and how often to look.
const LONGEST_WAIT: u64 = 600;
const WAIT_STEP: u64 = 10;
/// Targets that are measured on the reference machine and not on macOS (PRD-14 section 10.5).
const REFERENCE_ONLY: [&str; 3] = ["NFR-ART-002", "NFR-BRD-001", "NFR-HOK-001"];
/// Targets whose subject does not exist yet, with the release phase that brings it.
const NOT_MEASURED: [(&str, u8, &str); 9] = [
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

/// Builds the release binary, measures it, and leaves the report in the target directory.
pub fn run(
    root: &Path,
    attempt: Option<&str>,
    tools: &mut dyn Toolbox,
    time: &mut dyn FnMut(&Call) -> Option<Outcome>,
    out: &mut dyn Write,
) -> u8 {
    let reference = !cfg!(target_os = "macos");
    run_with(root, attempt, tools, time, out, reference, &Scale::REQUIRED)
}

/// `run` on the reference machine, or else on macOS, with homes of the size of `scale`.
fn run_with(
    root: &Path,
    attempt: Option<&str>,
    tools: &mut dyn Toolbox,
    time: &mut Time<'_>,
    out: &mut dyn Write,
    reference: bool,
    scale: &Scale,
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
    let data = folder.join("data");
    match std::fs::remove_dir_all(&data) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            say(format!(
                "benchmark: cannot remove '{}': {error}",
                data.display()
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
    let processors = std::thread::available_parallelism().map_or(1, usize::from);
    say(machine(root, processors, tools));
    say(format!(
        "load average before waiting: {}",
        load_average(root, tools)
    ));
    say(format!(
        "waited {} s, at most {LONGEST_WAIT} s, for a load average of {processors} or less",
        wait_for_other_work(root, processors, tools)
    ));
    say(format!(
        "load average at start: {}",
        load_average(root, tools)
    ));
    say(format!(
        "binary: release distribution build for {target}, version {}",
        workspace.version
    ));
    let setup = Setup {
        folder: data,
        launcher: &launcher,
        binary: &binary,
        scale,
    };
    let passed = targets(&setup, reference, time, &mut say).unwrap_or_else(|message| {
        say(message);
        false
    });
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
    if passed { EXIT_PASSED } else { EXIT_FAILED }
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

/// Measures every target, whatever the earlier ones say; an error stops the run, because what
/// cannot be trusted must not be judged.
fn targets(
    setup: &Setup<'_>,
    reference: bool,
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<bool, String> {
    let mut passed = launcher_cost(setup, time, say)?;
    launcher_parts(setup, time, say)?;
    passed &= calibration(setup, reference, time, say)?;
    let start = requirements::start_cost(setup, time, say)?;
    passed &= start;
    say(format!(
        "NFR-TEC-002: covered by the result of NFR-ARC-001: {}",
        if start { "passed" } else { "failed" }
    ));
    if reference {
        passed &= requirements::checker_and_stage(setup, time, say)?;
        passed &= requirements::board(setup, time, say)?;
        passed &= requirements::hooks(setup, time, say)?;
    } else {
        for requirement in REFERENCE_ONLY {
            say(format!(
                "{requirement}: measured on the reference machine only"
            ));
        }
    }
    Ok(passed)
}

/// An operation that needs no Argani home; its own is empty and inside the data folder.
fn plain(setup: &Setup<'_>, name: &'static str, command: &[&str]) -> Result<Operation, String> {
    let user_home = setup.folder.join("empty");
    std::fs::create_dir_all(&user_home)
        .map_err(|error| format!("benchmark: cannot write the data: {error}"))?;
    Ok(Operation {
        name,
        call: Call {
            command: command.iter().map(|&part| part.to_owned()).collect(),
            directory: user_home.clone(),
            input: None,
            argani_home: user_home.join(".argani"),
            user_home,
            capture: setup.folder.join("capture"),
        },
        expected: Expected::Success,
        limits: &[],
    })
}

/// NFR-DST-003: the p95 of a call through the launcher against the p95 of a direct call.
fn launcher_cost(
    setup: &Setup<'_>,
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<bool, String> {
    let launcher = setup.launcher.display().to_string();
    let binary = setup.binary.display().to_string();
    let operations = [
        plain(setup, "argani --version (direct)", &[&binary, "--version"])?,
        plain(
            setup,
            "argani --version (launcher)",
            &["sh", &launcher, "--version"],
        )?,
    ];
    let summaries = measure(Counts::DEFAULT, &operations, time, say)?;
    let [direct, through] = [&summaries[0], &summaries[1]];
    let passed = through.p95.saturating_sub(direct.p95) <= Duration::from_millis(LAUNCHER_LIMIT);
    say(format!(
        "NFR-DST-003: launcher p95 minus direct p95 is {:.3} ms, target at most {LAUNCHER_LIMIT} ms: {}",
        milliseconds(through.p95) - milliseconds(direct.p95),
        if passed { "passed" } else { "failed" }
    ));
    Ok(passed)
}

/// What the launcher spends its time on, for whoever has to make it faster; no target.
fn launcher_parts(
    setup: &Setup<'_>,
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<(), String> {
    let operations = [
        plain(setup, "part: sh", &["sh", "-c", ":"])?,
        plain(setup, "part: uname", &["uname", "-srm"])?,
        plain(
            setup,
            "part: sh that calls uname",
            &["sh", "-c", "system=$(uname -srm)"],
        )?,
    ];
    measure(Counts::DEFAULT, &operations, time, say)?;
    say("NFR-DST-003: the parts of the launcher are reported only".into());
    Ok(())
}

/// Whether the harness itself measures what it should, on this machine. The virtual macOS machines
/// of the workflow let `sleep` run far longer than asked, so there the result is only reported.
fn calibration(
    setup: &Setup<'_>,
    reference: bool,
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<bool, String> {
    let command: Vec<&str> = CALIBRATION.split(' ').collect();
    let operations = [plain(setup, CALIBRATION, &command)?];
    let summaries = measure(Counts::DEFAULT, &operations, time, say)?;
    let (lowest, highest) = CALIBRATION_BOUNDS;
    let bounds = Duration::from_millis(lowest)..=Duration::from_millis(highest);
    let within = bounds.contains(&summaries[0].p95);
    say(format!(
        "FR-TEC-015 AC 4: p95 of '{CALIBRATION}' is {:.3} ms, between {lowest} and {highest} ms: {}",
        milliseconds(summaries[0].p95),
        match (reference, within) {
            (true, true) => "passed",
            (true, false) => "failed",
            (false, true) => "within the bounds, reported only",
            (false, false) => "outside the bounds, reported only",
        }
    ));
    Ok(within || !reference)
}

fn machine(root: &Path, processors: usize, tools: &mut dyn Toolbox) -> String {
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
    let command: &[&str] = if cfg!(target_os = "macos") {
        &["sysctl", "-n", "vm.loadavg"]
    } else {
        &["cat", "/proc/loadavg"]
    };
    tools
        .capture(root, command)
        .map_or_else(|| "unknown".into(), |text| text.trim().to_owned())
}

/// Waits until the load of the last minute is no more than the processors can take, and returns
/// the seconds waited. The build before the measurement causes load too. A machine that stays busy
/// is measured all the same, and so is one whose load is unknown.
fn wait_for_other_work(root: &Path, processors: usize, tools: &mut dyn Toolbox) -> u64 {
    let mut waited = 0;
    while waited < LONGEST_WAIT && is_busy(&load_average(root, tools), processors) {
        tools.run(root, &["sleep", &WAIT_STEP.to_string()]);
        waited += WAIT_STEP;
    }
    waited
}

/// Linux prints `0.52 0.58 ...` and macOS `{ 0.52 0.58 ... }`; the first number is the last minute.
fn is_busy(load_average: &str, processors: usize) -> bool {
    load_average
        .split_whitespace()
        .find_map(|word| word.parse::<f64>().ok())
        .is_some_and(|load| load > processors as f64)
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
