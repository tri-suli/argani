//! A stand-in for the release binary: it answers each call as the product would and leaves the
//! same effects in the Argani home, so that no test takes a real measurement.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde_json::{Value, json};
use tempfile::TempDir;

use super::*;
use crate::check::tests::{METADATA, Recorder, metadata};

pub const FAST: Duration = Duration::from_millis(5);

/// Homes that are small enough to write in every test.
const SMALL: Scale = Scale {
    board_tasks: 2,
    projects: 2,
    tasks: 2,
    hook_projects: 1,
    hook_tasks: 2,
    messages: 10,
    transcript_bytes: 1000,
};

/// A repository with the launcher, and tools that "build" into its target directory.
pub fn repository() -> (TempDir, Recorder) {
    let root = TempDir::new().unwrap();
    std::fs::create_dir_all(root.path().join("src/launcher")).unwrap();
    std::fs::write(root.path().join("src/launcher/argani.sh"), "#!/bin/sh\n").unwrap();
    let mut tools = Recorder {
        binary: "binary".into(),
        ..Recorder::default()
    };
    let target = root.path().join("src/target");
    tools
        .outputs
        .insert(METADATA.into(), metadata(&target, "1.0.0-dev"));
    (root, tools)
}

/// The fields of the table row of `operation`: samples, p50, p95, p99, maximum.
pub fn row<'a>(output: &'a str, operation: &str) -> Vec<&'a str> {
    let line = output.lines().find_map(|line| line.strip_prefix(operation));
    let line = line.unwrap_or_else(|| panic!("no line for {operation}: {output}"));
    line.split_whitespace().collect()
}

pub fn outcome(elapsed: Duration) -> Outcome {
    Outcome {
        elapsed,
        output: String::new(),
        errors: String::new(),
    }
}

pub fn says(output: &Value) -> Option<Outcome> {
    Some(Outcome {
        output: output.to_string(),
        ..outcome(FAST)
    })
}

/// The arguments of the binary, whether it is called directly or through the launcher.
pub fn arguments(call: &Call) -> Vec<&str> {
    let skipped = if call.command[0] == "sh" { 2 } else { 1 };
    call.command[skipped..].iter().map(String::as_str).collect()
}

fn folders(folder: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .map(|entry| entry.unwrap().path())
        .collect();
    found.sort();
    found
}

fn board(call: &Call) -> Value {
    let projects: Vec<Value> = folders(&call.argani_home.join("projects"))
        .iter()
        .map(|project| {
            let tasks: Vec<Value> = folders(&project.join("tasks"))
                .iter()
                .map(|task| {
                    let stage = if task.join("review").is_dir() {
                        data::STAGE
                    } else if task.join("spec.md").is_file() {
                        "needs-spec-approval"
                    } else {
                        "needs-intake"
                    };
                    json!({"stage": stage, "warnings": []})
                })
                .collect();
            json!({"error": null, "warnings": [], "tasks": tasks})
        })
        .collect();
    json!({"result": "ok", "data": {"projects": projects}})
}

fn record(call: &Call, event: &Value) {
    let path = call.argani_home.join("events/day.jsonl");
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .open(path)
        .unwrap();
    std::io::Write::write_all(&mut file, format!("{event}\n").as_bytes()).unwrap();
}

fn tokens(transcript: &Value) -> u64 {
    let text = std::fs::read_to_string(transcript.as_str().unwrap()).unwrap();
    let usages = text.lines().filter(|line| line.contains("\"usage\""));
    usages.count() as u64 * 10
}

fn hook(call: &Call, event: &str) -> Option<Outcome> {
    let input = std::fs::read_to_string(call.input.as_ref().unwrap()).unwrap();
    let input: Value = serde_json::from_str(&input).unwrap();
    let decision =
        |permission| says(&json!({"hookSpecificOutput": {"permissionDecision": permission}}));
    let target = input["tool_input"]["file_path"]
        .as_str()
        .unwrap_or_default();
    let inside = Path::new(target).starts_with(&call.argani_home);
    match event {
        "before-write" | "before-read" if inside => return decision("allow"),
        "before-shell" => {
            record(call, &json!({"event": "write-denied"}));
            return decision("deny");
        }
        "agent-start" => record(call, &json!({"event": "agent-start"})),
        "agent-stop" => record(
            call,
            &json!({"event": "agent-stop", "run": 2,
                "tokens": {"total": tokens(&input["agent_transcript_path"])}}),
        ),
        "after-tool" => {
            let file = call
                .argani_home
                .join("projects/project-01/claims/1.activity.json");
            std::fs::write(file, "{}").unwrap();
        }
        _ => {}
    }
    Some(outcome(FAST))
}

pub fn answer(call: &Call) -> Option<Outcome> {
    if call.command[0] == "sleep" {
        return Some(outcome(FAST));
    }
    match arguments(call)[..] {
        ["hook", event] => hook(call, event),
        ["board", ..] => says(&board(call)),
        ["check", ..] => says(&json!({"result": "ok", "data": {"violations": []}})),
        ["task", "sync", ..] => says(&json!({"result": "ok"})),
        _ => Some(outcome(FAST)),
    }
}

pub fn run_small(
    root: &TempDir,
    attempt: Option<&str>,
    tools: &mut Recorder,
    time: &mut Time<'_>,
    out: &mut Vec<u8>,
) -> u8 {
    run_with(root.path(), attempt, tools, time, out, true, &SMALL)
}

/// The exit code and the report of a run with small homes, on the reference machine or on macOS.
pub fn run_fake(
    reference: bool,
    mut time: impl FnMut(&Call) -> Option<Outcome>,
) -> (u8, String, TempDir) {
    let (root, mut tools) = repository();
    let mut out = Vec::new();
    let code = run_with(
        root.path(),
        None,
        &mut tools,
        &mut time,
        &mut out,
        reference,
        &SMALL,
    );
    (code, String::from_utf8(out).unwrap(), root)
}
