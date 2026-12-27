//! One measured operation, what proves that a call of it did its work, and the measuring.

use std::path::PathBuf;
use std::time::Duration;

use serde_json::Value;

use super::call::{Call, Outcome};

pub type Time<'a> = dyn FnMut(&Call) -> Option<Outcome> + 'a;

/// Calls before the measured ones, and measured calls.
#[derive(Clone, Copy)]
pub struct Counts {
    pub warmup: usize,
    pub samples: usize,
}

impl Counts {
    /// Where a requirement names no other numbers (PRD-14 section 10.5).
    pub const DEFAULT: Self = Self {
        warmup: 50,
        samples: 1000,
    };
}

/// What a call must answer. A fast error must never count as a fast result.
pub enum Expected {
    Success,
    /// A hook that has nothing to decide.
    Silent,
    Allow,
    Deny,
    /// A hook that writes this file, which is removed before each call.
    Activity(PathBuf),
    /// A board without a problem, with this many projects and this many tasks in each stage.
    Board {
        projects: usize,
        stages: Vec<(&'static str, usize)>,
    },
    /// An artifact without a violation.
    Checked,
    Synced,
}

/// A percentile that may be at most so many milliseconds.
#[derive(Clone, Copy)]
pub enum Limit {
    P95(u64),
    P99(u64),
}

pub struct Operation {
    pub name: &'static str,
    pub call: Call,
    pub expected: Expected,
    pub limits: &'static [Limit],
}

pub struct Summary {
    pub count: usize,
    pub p50: Duration,
    pub p95: Duration,
    pub p99: Duration,
    pub maximum: Duration,
}

impl Summary {
    /// `samples` must not be empty.
    pub fn of(samples: &[Duration]) -> Self {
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

pub fn milliseconds(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

fn json_of(output: &str) -> Value {
    serde_json::from_str(output).unwrap_or_default()
}

/// Why the answer is not the expected one.
fn problem(expected: &Expected, outcome: &Outcome) -> Option<&'static str> {
    let answer = || json_of(&outcome.output);
    let decision = || answer()["hookSpecificOutput"]["permissionDecision"].clone();
    let silent = outcome.errors.is_empty();
    let right = match expected {
        Expected::Success => true,
        Expected::Silent => silent && outcome.output.is_empty(),
        Expected::Activity(file) => silent && outcome.output.is_empty() && file.is_file(),
        Expected::Allow => silent && decision() == "allow",
        Expected::Deny => silent && decision() == "deny",
        Expected::Checked => {
            let answer = answer();
            answer["result"] == "ok" && answer["data"]["violations"] == serde_json::json!([])
        }
        Expected::Synced => answer()["result"] == "ok",
        Expected::Board { projects, stages } => {
            return board_problem(&answer(), *projects, stages);
        }
    };
    (!right).then_some("the answer is not the expected one")
}

fn board_problem(
    answer: &Value,
    projects: usize,
    stages: &[(&str, usize)],
) -> Option<&'static str> {
    let empty = Vec::new();
    let found = answer["data"]["projects"].as_array().unwrap_or(&empty);
    let listed: Vec<&Value> = found
        .iter()
        .flat_map(|project| project["tasks"].as_array().unwrap_or(&empty))
        .collect();
    let without = |value: &Value| value["warnings"] == serde_json::json!([]);
    let tasks: usize = stages.iter().map(|(_, count)| count).sum();
    let in_stage = |stage| listed.iter().filter(|task| task["stage"] == stage).count();
    if answer["result"] != "ok" || found.len() != projects || listed.len() != tasks {
        Some("the board does not show every project and task")
    } else if !found
        .iter()
        .all(|project| project["error"].is_null() && without(project))
        || !listed.iter().all(|task| without(task))
    {
        Some("the board shows a problem")
    } else if !stages
        .iter()
        .all(|&(stage, count)| in_stage(stage) == count)
    {
        Some("a task is not in the expected stage")
    } else {
        None
    }
}

/// The start of what a process printed, for a message.
fn shown(printed: &str) -> String {
    printed.chars().take(600).collect()
}

/// One call of `operation`, or why it does not count.
pub fn sample(operation: &Operation, time: &mut Time<'_>) -> Result<Duration, String> {
    let name = operation.name;
    let command = operation.call.command.join(" ");
    if let Expected::Activity(file) = &operation.expected {
        match std::fs::remove_file(file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!(
                    "benchmark: cannot remove '{}': {error}",
                    file.display()
                ));
            }
            _ => {}
        }
    }
    // Without the advice to run it: outside the benchmark it would use the home of the person.
    let outcome = time(&operation.call).ok_or_else(|| {
        let printed = shown(&operation.call.printed());
        format!("benchmark: '{name}' did not succeed; '{command}' printed: {printed}")
    })?;
    match problem(&operation.expected, &outcome) {
        None => Ok(outcome.elapsed),
        Some(problem) => {
            let answer = shown(&format!("{}{}", outcome.errors, outcome.output));
            Err(format!(
                "benchmark: '{name}' did not do its work: {problem}; '{command}' answered: {answer}"
            ))
        }
    }
}

/// Takes the samples of the operations in turns, so that a change in the load of the machine hits
/// all of them alike, and reports one table row for each.
pub fn measure(
    counts: Counts,
    operations: &[Operation],
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<Vec<Summary>, String> {
    let mut samples = vec![Vec::new(); operations.len()];
    for call in 0..counts.warmup + counts.samples {
        for (operation, taken) in operations.iter().zip(&mut samples) {
            let elapsed = sample(operation, time)?;
            if call >= counts.warmup {
                taken.push(elapsed);
            }
        }
    }
    say(format!(
        "warmup calls not counted: {}; times in milliseconds",
        counts.warmup
    ));
    say(format!(
        "{:<32}{:>8}{:>10}{:>10}{:>10}{:>10}",
        "operation", "samples", "p50", "p95", "p99", "maximum"
    ));
    let summaries: Vec<Summary> = samples.iter().map(|taken| Summary::of(taken)).collect();
    for (operation, summary) in operations.iter().zip(&summaries) {
        say(format!(
            "{:<32}{:>8}{:>10.3}{:>10.3}{:>10.3}{:>10.3}",
            operation.name,
            summary.count,
            milliseconds(summary.p50),
            milliseconds(summary.p95),
            milliseconds(summary.p99),
            milliseconds(summary.maximum)
        ));
    }
    Ok(summaries)
}

/// Measures, and judges every percentile that `requirement` names.
pub fn judge(
    requirement: &str,
    counts: Counts,
    operations: &[Operation],
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<bool, String> {
    let summaries = measure(counts, operations, time, say)?;
    let mut passed = true;
    for (operation, summary) in operations.iter().zip(&summaries) {
        for limit in operation.limits {
            let (percentile, found, most) = match *limit {
                Limit::P95(most) => ("p95", summary.p95, most),
                Limit::P99(most) => ("p99", summary.p99, most),
            };
            let met = found <= Duration::from_millis(most);
            passed &= met;
            say(format!(
                "{requirement}: {percentile} of '{}' is {:.3} ms, target at most {most} ms: {}",
                operation.name,
                milliseconds(found),
                if met { "passed" } else { "failed" }
            ));
        }
    }
    Ok(passed)
}
