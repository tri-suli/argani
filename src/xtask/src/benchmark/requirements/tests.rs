//! The gates of the requirements with generated data, and that wrong data stops the run.

use std::collections::BTreeMap;
use std::time::{Duration, UNIX_EPOCH};

use tempfile::TempDir;

use super::super::call::Outcome;
use super::super::testing::{FAST, answer, arguments, outcome, row, run_fake, says};
use super::*;

/// Every gated operation: the report name, how its calls are recognised, and the percentile with
/// its target in milliseconds.
const GATES: [(&str, &str, &str, &str, u64); 21] = [
    (
        "NFR-ARC-001",
        "start: argani --version",
        "start: --version",
        "p95",
        10,
    ),
    (
        "NFR-ARC-001",
        "start: hook before-write 20 KB",
        "start: hook before-write",
        "p95",
        50,
    ),
    (
        "NFR-ART-002",
        "check of a 200 KB artifact",
        "stage: check",
        "p95",
        50,
    ),
    (
        "NFR-ART-002",
        "task sync (stage of one task)",
        "stage: task sync",
        "p95",
        100,
    ),
    (
        "NFR-BRD-001",
        "board of one project",
        "board-one: board",
        "p95",
        300,
    ),
    (
        "NFR-BRD-001",
        "board of all projects",
        "board-all: board",
        "p95",
        1500,
    ),
    (
        "NFR-HOK-001",
        "before-write inside the home",
        "write-inside",
        "p95",
        100,
    ),
    (
        "NFR-HOK-001",
        "before-write inside the home",
        "write-inside",
        "p99",
        200,
    ),
    (
        "NFR-HOK-001",
        "before-write outside the home",
        "write-outside",
        "p95",
        100,
    ),
    (
        "NFR-HOK-001",
        "before-write outside the home",
        "write-outside",
        "p99",
        200,
    ),
    (
        "NFR-HOK-001",
        "before-read inside a task",
        "read-inside",
        "p95",
        100,
    ),
    (
        "NFR-HOK-001",
        "before-read outside a task",
        "read-outside",
        "p95",
        100,
    ),
    ("NFR-HOK-001", "before-shell", "shell", "p95", 100),
    ("NFR-HOK-001", "before-shell", "shell", "p99", 200),
    ("NFR-HOK-001", "agent-start", "start", "p95", 100),
    ("NFR-HOK-001", "agent-start", "start", "p99", 200),
    (
        "NFR-HOK-001",
        "agent-stop 20 MB transcript",
        "stop",
        "p95",
        100,
    ),
    (
        "NFR-HOK-001",
        "agent-stop 20 MB transcript",
        "stop",
        "p99",
        200,
    ),
    ("NFR-HOK-001", "after-tool", "after-tool", "p95", 100),
    ("NFR-HOK-001", "after-tool", "after-tool", "p99", 200),
    (
        "NFR-HOK-001",
        "before-read inside a task",
        "read-inside",
        "p99",
        200,
    ),
];

/// The input name of a launched hook call, else the home and the first words of the call.
fn kind(call: &Call) -> String {
    if call.command[0] == "sh" && arguments(call)[0] == "hook" {
        let input = call.input.as_ref().unwrap();
        return input.file_stem().unwrap().to_string_lossy().into_owned();
    }
    if call.command[0] == "sleep" {
        return "sleep".into();
    }
    let home = call.user_home.file_name().unwrap().to_string_lossy();
    let words = match arguments(call)[..] {
        [first @ ("hook" | "task"), second, ..] => format!("{first} {second}"),
        [first, ..] => first.to_owned(),
        [] => String::new(),
    };
    format!("{home}: {words}")
}

/// Runs with each kind of call taking `time`, told the number of the call of that kind.
fn timed(time: impl Fn(&str, usize) -> Option<Duration>) -> (u8, String) {
    let mut calls = BTreeMap::new();
    let (code, output, _root) = run_fake(true, |call| {
        let kind = kind(call);
        let number = calls.entry(kind.clone()).or_insert(0);
        *number += 1;
        let found = answer(call)?;
        Some(Outcome {
            elapsed: time(&kind, *number).unwrap_or(found.elapsed),
            ..found
        })
    });
    (code, output)
}

/// All calls of the kinds of `percentile` take their target and `extra` microseconds more.
fn at_target(percentile: &'static str, extra: u64) -> (u8, String) {
    timed(move |kind, number| {
        let (.., limit) = GATES
            .iter()
            .find(|gate| gate.2 == kind && gate.3 == percentile)?;
        let target = Duration::from_millis(*limit) + Duration::from_micros(extra);
        // Above the p99 only: 2 calls of 100 among those that are measured.
        (percentile == "p95" || number % 50 == 0).then_some(target)
    })
}

#[test]
fn passes_each_gate_at_its_target_and_fails_it_above() {
    for percentile in ["p95", "p99"] {
        for (extra, verdict, expected) in [(0, "passed", 0), (1, "failed", 1)] {
            let (code, output) = at_target(percentile, extra);
            // The launcher is judged against a direct call, and both stay fast here.
            assert_eq!(code, expected, "{output}");
            for (requirement, name, _, _, limit) in GATES.iter().filter(|gate| gate.3 == percentile)
            {
                let start = format!("{requirement}: {percentile} of '{name}' is ");
                let end = format!("target at most {limit} ms: {verdict}");
                assert!(
                    output
                        .lines()
                        .any(|line| line.starts_with(&start) && line.ends_with(&end)),
                    "{start}{end}: {output}"
                );
            }
        }
    }
}

#[test]
fn fails_for_one_slow_operation_and_still_measures_the_rest() {
    let (code, output) =
        timed(|kind, _| (kind == "start: hook before-write").then_some(Duration::from_millis(60)));
    assert_eq!(code, 1, "{output}");
    assert!(output.contains("NFR-TEC-002: covered by the result of NFR-ARC-001: failed"));
    assert!(
        output.contains("NFR-HOK-001: p99 of 'after-tool' is "),
        "{output}"
    );
}

#[test]
fn takes_the_samples_that_each_requirement_names() {
    let (code, output, _root) = run_fake(true, answer);
    assert_eq!(code, 0, "{output}");
    for (operation, samples) in [
        ("start: argani --version", "200"),
        ("check of a 200 KB artifact", "1000"),
        ("board of one project", "100"),
        ("board of all projects", "100"),
        ("after-tool", "1000"),
        ("agent-stop 100 MB, no target", "20"),
    ] {
        assert_eq!(row(&output, operation)[0], samples, "{output}");
    }
    assert!(output.contains("warmup calls not counted: 10;"), "{output}");
    assert!(output.contains("NFR-TEC-002: covered by the result of NFR-ARC-001: passed"));
    assert!(!output.contains("of 'agent-stop 100 MB"), "{output}");
}

#[test]
fn measures_only_the_start_cost_and_the_launcher_on_macos() {
    let (code, output, _root) = run_fake(false, answer);
    assert_eq!(code, 0, "{output}");
    for requirement in ["NFR-ART-002", "NFR-BRD-001", "NFR-HOK-001"] {
        let line = format!("{requirement}: measured on the reference machine only");
        assert!(output.contains(&line), "{output}");
    }
    assert!(output.contains("NFR-ARC-001: p95"), "{output}");
    assert!(output.contains("NFR-DST-003: launcher p95"), "{output}");
    assert!(!output.contains("after-tool"), "{output}");
}

/// Runs with the calls of one kind answered by `broken`; the run must stop there and name it.
fn stops(broken_kind: &str, broken: impl Fn(&Call) -> Option<Outcome>, expected: &str) {
    let mut after = 0;
    let mut stopped = false;
    let (code, output, _root) = run_fake(true, |call| {
        after += usize::from(stopped);
        if kind(call) == broken_kind {
            stopped = true;
            return broken(call);
        }
        answer(call)
    });
    assert_eq!(code, 1, "{output}");
    assert!(output.contains(expected), "{expected}: {output}");
    // Nothing is measured after data that cannot be trusted.
    assert!(after < 10, "{after} calls after the wrong answer");
    assert!(output.contains("load average at end"), "{output}");
}

#[test]
fn stops_on_a_board_that_shows_a_problem() {
    let board = |warnings: Value, stage: &str, count: usize| {
        let tasks = vec![json!({"stage": stage, "warnings": warnings}); count];
        says(&json!({"result": "ok",
            "data": {"projects": [{"error": null, "warnings": [], "tasks": tasks}]}}))
    };
    for (warnings, stage, count, expected) in [
        (
            json!([{"key": "x"}]),
            data::STAGE,
            2,
            "the board shows a problem",
        ),
        (json!([]), "needs-build", 2, "not in the expected stage"),
        (
            json!([]),
            data::STAGE,
            1,
            "does not show every project and task",
        ),
    ] {
        stops(
            "board-one: board",
            |_| board(warnings.clone(), stage, count),
            expected,
        );
    }
}

#[test]
fn stops_on_a_hook_that_does_not_do_its_work() {
    // A fast failure answers nothing and exits 0.
    let silent = |_: &Call| Some(outcome(FAST));
    stops(
        "write-inside",
        silent,
        "'before-write inside the home' did not do its work",
    );
    stops("after-tool", silent, "'after-tool' did not do its work");
    let failing = |call: &Call| {
        answer(call).map(|found| Outcome {
            errors: "argani hook: x\n".into(),
            ..found
        })
    };
    stops(
        "read-outside",
        failing,
        "'before-read outside a task' did not do its work",
    );
    stops("start", silent, "complete 'agent-start' events");
    stops("stop", silent, "complete 'agent-stop' events");
    stops(
        "stage: board",
        silent,
        "'board of the generated data' did not do its work",
    );
    stops(
        "hooks: board",
        silent,
        "'board of the generated data' did not do its work",
    );
    stops(
        "stage: check",
        silent,
        "'check of a 200 KB artifact' did not do its work",
    );
    stops("start: hook before-write", |_| None, "did not succeed");
}

#[test]
fn writes_the_homes_that_the_requirements_name() {
    let folder = TempDir::new().unwrap();
    let home = data::hook_home(folder.path(), 10, 10, UNIX_EPOCH).unwrap();
    let count = |relative: &str| {
        let projects = std::fs::read_dir(home.root().join("projects")).unwrap();
        projects
            .map(|project| {
                let inside = project.unwrap().path().join(relative);
                std::fs::read_dir(inside).map_or(0, Iterator::count)
            })
            .sum::<usize>()
    };
    assert_eq!((count("tasks"), count("claims")), (100, 5));
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    let claim = read(home.root().join("projects/project-05/claims/1.json"));
    let claim: Value = serde_json::from_str(&claim).unwrap();
    assert_eq!(claim["runningAgents"].as_array().unwrap().len(), 2);

    let task = home.task(10, 1);
    assert_eq!(read(task.join("history.jsonl")).lines().count(), 50);
    assert_eq!(read(task.join("intent.md")).matches("[ ]").count(), 10);
    for round in 1..=3 {
        assert!(
            task.join(format!("review/round-{round}/acceptance.md"))
                .is_file()
        );
    }
    home.add_large_task(1, 99, data::CHECKED_SPEC).unwrap();
    let size = read(home.task(1, 99).join("spec.md")).len();
    assert!((199 * 1024..=data::CHECKED_SPEC).contains(&size), "{size}");

    let transcript = folder.path().join("t.jsonl");
    let tokens = data::transcript(&transcript, &task, 2000, 1 << 20).unwrap();
    let text = read(transcript);
    assert_eq!((text.lines().count(), tokens), (2000, 10_000));
    assert!(text.len() > 1 << 20);
    for (seconds, expected) in [
        (0, "1970-01-01T00:00:00.000Z"),
        (951_782_400, "2000-02-29T00:00:00.000Z"),
        (1_798_761_599, "2026-12-31T23:59:59.000Z"),
    ] {
        let time = UNIX_EPOCH + Duration::from_secs(seconds);
        assert_eq!(data::timestamp(time), expected);
    }
}
