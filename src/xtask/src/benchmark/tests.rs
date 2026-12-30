use std::ffi::OsStr;
use std::time::{Duration, Instant};

use serde_json::Value;
use tempfile::TempDir;

use super::operation::Summary;
use super::*;
use crate::process::Captured;

use super::testing::{FAST, answer, outcome, repository, row, run_fake, run_small};

const WARMUP: usize = Counts::DEFAULT.warmup;
const SAMPLES: usize = Counts::DEFAULT.samples;

/// Runs the benchmark with a timer for `--version` calls that is told the number of the call,
/// per way of calling; every other call answers like the product.
fn measured(timer: impl Fn(bool, usize) -> Option<Duration>) -> (u8, String, TempDir) {
    let mut calls = [0, 0];
    run_fake(true, |call| {
        let launched = call.command[0] == "sh";
        let version = call.command.last().is_some_and(|last| last == "--version");
        // Those of NFR-ARC-001 are answered as every other call.
        if !version || call.user_home.ends_with("start") {
            return answer(call);
        }
        calls[usize::from(launched)] += 1;
        timer(launched, calls[usize::from(launched)]).map(outcome)
    })
}

#[test]
fn takes_percentiles_by_nearest_rank() {
    let samples: Vec<Duration> = (1..=200).rev().map(Duration::from_millis).collect();
    let summary = Summary::of(&samples);
    assert_eq!(summary.count, 200);
    assert_eq!(summary.p50, Duration::from_millis(100));
    assert_eq!(summary.p95, Duration::from_millis(190));
    assert_eq!(summary.p99, Duration::from_millis(198));
    assert_eq!(summary.maximum, Duration::from_millis(200));
    // The rank is rounded up, and one sample is every percentile.
    let ten: Vec<Duration> = (1..=10).map(Duration::from_millis).collect();
    assert_eq!(Summary::of(&ten).p95, Duration::from_millis(10));
    assert_eq!(Summary::of(&ten[..1]).p50, Duration::from_millis(1));
}

#[test]
fn leaves_the_warmup_calls_out() {
    let (code, output, _root) = measured(|_, call| {
        Some(if call <= WARMUP {
            Duration::from_secs(1)
        } else {
            FAST
        })
    });
    assert_eq!(code, 0, "{output}");
    assert!(!output.contains("1000.000"), "{output}");
}

#[test]
fn reports_every_operation_and_writes_the_report() {
    // The measured calls take 1 to 1000 microseconds, through the launcher one millisecond more.
    let (code, output, root) = measured(|launcher, call| {
        let taken = Duration::from_micros(call.saturating_sub(WARMUP) as u64);
        Some(taken + Duration::from_millis(u64::from(launcher)))
    });
    assert_eq!(code, 0, "{output}");
    for (operation, expected) in [
        (
            "argani --version (direct)",
            ["1000", "0.500", "0.950", "0.990", "1.000"],
        ),
        (
            "argani --version (launcher)",
            ["1000", "1.500", "1.950", "1.990", "2.000"],
        ),
    ] {
        assert_eq!(row(&output, operation), expected, "{output}");
    }
    for word in [
        "samples", "p50", "p95", "p99", "maximum", "machine:", "CPUs",
    ] {
        assert!(output.contains(word), "{word}: {output}");
    }
    let file = root.path().join("src/target/benchmark/report.txt");
    assert_eq!(std::fs::read_to_string(file).unwrap(), output);
}

#[test]
fn reports_the_parts_of_the_launcher_without_judging_them() {
    let (code, output, _root) = run_fake(false, |call| {
        let part = ["sh -c :", "uname -srm", "sh -c system=$(uname -srm)"]
            .contains(&call.command.join(" ").as_str());
        if part {
            return Some(outcome(Duration::from_secs(1)));
        }
        answer(call)
    });
    assert_eq!(code, 0, "{output}");
    for part in ["part: sh  ", "part: uname", "part: sh that calls uname"] {
        assert_eq!(row(&output, part)[..2], ["1000", "1000.000"], "{output}");
    }
}

#[test]
fn judges_the_launcher_by_the_95th_percentile() {
    let slow = |calls: usize| {
        measured(move |launcher, call| {
            Some(if launcher && call > WARMUP && call <= WARMUP + calls {
                Duration::from_millis(50)
            } else {
                FAST
            })
        })
    };
    let (code, output, _root) = slow(40);
    assert_eq!(code, 0, "{output}");
    let (code, output, _root) = slow(60);
    assert_eq!(code, 1, "{output}");
}

#[test]
fn names_the_run_that_the_workflow_started() {
    let attempt = |attempt| {
        let (root, mut tools) = repository();
        let mut out = Vec::new();
        run_small(&root, attempt, &mut tools, &mut answer, &mut out);
        String::from_utf8(out).unwrap()
    };
    let output = attempt(Some("second, after a failed first run"));
    assert!(
        output.contains("\nrun: second, after a failed first run\n"),
        "{output}"
    );
    assert!(!attempt(None).contains("\nrun:"));
}

/// A machine that shows each of `loads` once and then stays at the last one.
struct Machine {
    loads: Vec<&'static str>,
    commands: Vec<String>,
}

impl Toolbox for Machine {
    fn output(&mut self, _: &Path, _: &[&str]) -> Option<Captured> {
        let stdout = if self.loads.len() > 1 {
            self.loads.remove(0)
        } else {
            self.loads.first()?
        };
        Some(Captured {
            code: Some(0),
            stdout: format!("{stdout}\n"),
            stderr: String::new(),
        })
    }

    fn run_with(&mut self, _: &Path, command: &[&str], _: &[(&str, &OsStr)]) -> bool {
        self.commands.push(command.join(" "));
        true
    }
}

#[test]
fn waits_for_other_work_to_end_but_not_forever() {
    for (loads, expected) in [
        (vec!["3.00 9.00 9.00 1/234 5678"], 0),
        (
            vec!["3.01 0.00 0.00 1/234 5678", "2.99 0.00 0.00 1/234 5678"],
            10,
        ),
        (
            vec![
                "{ 39.91 20.00 9.00 }",
                "{ 8.00 20.00 9.00 }",
                "{ 1.50 9.00 9.00 }",
            ],
            20,
        ),
        (vec!["{ 39.91 20.00 9.00 }"], 600),
        // A load that cannot be read.
        (vec![], 0),
        (vec!["no number"], 0),
    ] {
        let mut tools = Machine {
            loads: loads.clone(),
            commands: Vec::new(),
        };
        let waited = wait_for_other_work(Path::new("."), 3, &mut tools);
        assert_eq!(waited, expected, "{loads:?}");
        let pauses = usize::try_from(expected / 10).unwrap();
        assert_eq!(tools.commands, vec!["sleep 10"; pauses], "{loads:?}");
    }
}

#[test]
fn waits_after_the_build_and_reports_how_long() {
    let (root, mut tools) = repository();
    for command in ["cat /proc/loadavg", "sysctl -n vm.loadavg"] {
        tools.outputs.insert(command.into(), "99999.00 1.00".into());
    }
    let mut out = Vec::new();
    let code = run_small(&root, None, &mut tools, &mut answer, &mut out);
    let output = String::from_utf8(out).unwrap();
    assert_eq!(code, 0, "{output}");
    assert!(
        output.contains("\nwaited 600 s, at most 600 s, "),
        "{output}"
    );
    let position = |start| {
        let found = tools
            .commands
            .iter()
            .position(|line| line.starts_with(start));
        found.unwrap_or_else(|| panic!("no '{start}': {:?}", tools.commands))
    };
    assert!(position("cargo build") < position("sleep 10"));
}

#[test]
fn leaves_no_report_of_an_earlier_run() {
    let (root, mut tools) = repository();
    let file = root.path().join("src/target/benchmark/report.txt");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "old").unwrap();
    tools.failing = Some("cargo build".into());
    let code = run_small(&root, None, &mut tools, &mut answer, &mut Vec::new());
    assert_eq!(code, 1);
    assert!(!file.exists());
}

/// The harness measures a command that sleeps 5 ms. Each sample is held against the time around
/// the call, which is true on every machine; the upper bound of FR-TEC-015 AC 4 depends on the
/// load, so `cargo xtask benchmark` checks it itself.
#[cfg(unix)]
#[test]
fn measures_a_sleeping_command_a_thousand_times() {
    let (root, mut tools) = repository();
    let mut slept = 0;
    let mut out = Vec::new();
    run_small(
        &root,
        None,
        &mut tools,
        &mut |call| {
            if call.command[0] != "sleep" {
                return answer(call);
            }
            slept += 1;
            let around = Instant::now();
            let timed = time_process(call).unwrap();
            assert!(
                timed.elapsed >= FAST && timed.elapsed <= around.elapsed(),
                "{timed:?}"
            );
            Some(timed)
        },
        &mut out,
    );
    let output = String::from_utf8(out).unwrap();
    assert_eq!(slept, WARMUP + SAMPLES);
    let fields = row(&output, CALIBRATION);
    assert_eq!(fields[0], "1000", "{output}");
    for field in &fields[1..] {
        assert!(field.parse::<f64>().unwrap() >= 5.0, "{output}");
    }
}

#[test]
fn fails_when_the_calibration_is_outside_its_bounds_except_on_macos() {
    let calibrated = |reference, microseconds| {
        let (code, output, _root) = run_fake(reference, |call| {
            if call.command[0] == "sleep" {
                assert_eq!(call.command, ["sleep", "0.005"]);
                return Some(outcome(Duration::from_micros(microseconds)));
            }
            answer(call)
        });
        (code, output)
    };
    for (reference, microseconds, code, verdict) in [
        (true, 4_999, 1, "failed"),
        (true, 5_000, 0, "passed"),
        (true, 15_000, 0, "passed"),
        (true, 15_001, 1, "failed"),
        // On macOS the result is no gate, and the report says so.
        (false, 15_000, 0, "within the bounds, reported only"),
        (false, 15_001, 0, "outside the bounds, reported only"),
    ] {
        let (found, output) = calibrated(reference, microseconds);
        assert_eq!(found, code, "{output}");
        assert!(
            output.contains(&format!("between 5 and 15 ms: {verdict}\n")),
            "{output}"
        );
    }
}

#[test]
fn measures_the_release_binary_through_the_packaged_launcher() {
    let (root, mut tools) = repository();
    let mut commands = Vec::new();
    let mut out = Vec::new();
    run_small(
        &root,
        None,
        &mut tools,
        &mut |call| {
            commands.push(call.command.join(" "));
            answer(call)
        },
        &mut out,
    );
    assert!(
        tools
            .commands
            .iter()
            .any(|line| line.contains("--release")
                && line.contains("--features release-distribution")),
        "{:?}",
        tools.commands
    );
    let native = root.path().join("src/target/benchmark/package/native");
    let binary = native
        .join(crate::product::local_target().unwrap())
        .join("argani");
    assert_eq!(std::fs::read_to_string(&binary).unwrap(), "binary");
    assert_eq!(commands[0], format!("{} --version", binary.display()));
    assert_eq!(
        commands[1],
        format!("sh {} --version", native.join("argani").display())
    );
}

#[test]
fn fails_when_the_launcher_adds_more_than_the_target() {
    let added = |nanoseconds| {
        measured(move |launcher, _| {
            Some(if launcher {
                FAST + Duration::from_nanos(nanoseconds)
            } else {
                FAST
            })
        })
    };
    let (code, output, _root) = added(10_000_000);
    assert_eq!(code, 0, "{output}");
    assert!(output.contains("10.000 ms, target at most 10 ms: passed"));
    let (code, output, root) = added(10_001_000);
    assert_eq!(code, 1, "{output}");
    assert!(output.contains("10.001 ms, target at most 10 ms: failed"));
    assert!(
        root.path()
            .join("src/target/benchmark/report.txt")
            .is_file()
    );
}

#[test]
fn fails_when_a_call_does_not_succeed() {
    let (code, output, _root) = measured(|launcher, call| (!launcher || call < 60).then_some(FAST));
    assert_eq!(code, 1, "{output}");
    assert!(output.contains("argani --version (launcher)"), "{output}");
    assert!(output.contains("did not succeed"), "{output}");
}

#[test]
fn lists_every_later_target_as_not_measured() {
    let (_, output, _root) = measured(|_, _| Some(FAST));
    for requirement in [
        "NFR-AGT-001",
        "NFR-FAC-001",
        "NFR-DST-004",
        "NFR-OFC-001",
        "NFR-OFC-007",
        "NFR-OFC-008",
        "NFR-UXF-009",
        "NFR-RAI-004",
        "NFR-OVR-003",
    ] {
        let start = format!("{requirement}: not measured before release phase ");
        assert!(
            output.lines().any(|line| line.starts_with(&start)),
            "{requirement}: {output}"
        );
    }
}

/// The system timer starts one new process per call and measures until it has exited.
#[cfg(unix)]
#[test]
fn times_one_new_process_per_sample() {
    let directory = TempDir::new().unwrap();
    let script = "echo $$ >> processes; sleep 0.005";
    let shell = |script: &str| Call {
        command: ["sh", "-c", script].map(str::to_owned).to_vec(),
        directory: directory.path().to_owned(),
        input: None,
        user_home: directory.path().to_owned(),
        argani_home: directory.path().join(".argani"),
        capture: directory.path().join("capture"),
    };
    for _ in 0..3 {
        // Only the lower bound holds on every machine: the process sleeps that long.
        let elapsed = time_process(&shell(script)).unwrap().elapsed;
        assert!(elapsed >= FAST, "{elapsed:?}");
    }
    let processes = std::fs::read_to_string(directory.path().join("processes")).unwrap();
    let processes: std::collections::BTreeSet<&str> = processes.lines().collect();
    assert_eq!(processes.len(), 3);
    let failing = shell("echo output; echo problem >&2; exit 1");
    assert!(time_process(&failing).is_none());
    assert_eq!(failing.printed(), "problem\noutput\n");
    let missing = Call {
        command: vec!["argani-no-such-program".into()],
        ..shell("")
    };
    assert!(time_process(&missing).is_none());
    // The process sees the homes of the benchmark, never those of who runs it.
    let found = time_process(&shell("echo \"$HOME $ARGANI_HOME\"; echo problem >&2")).unwrap();
    let home = directory.path().display();
    assert_eq!(found.output, format!("{home} {home}/.argani\n"));
    assert_eq!(found.errors, "problem\n");
}

#[test]
fn passes_the_gate_only_when_every_target_passed_one_of_two_runs() {
    let linux = "x86_64-unknown-linux-musl";
    let mac = "aarch64-apple-darwin";
    let judged = |results: &[&str]| {
        let mut out = Vec::new();
        let code = gate(results, &mut out);
        (code, String::from_utf8(out).unwrap())
    };
    let pair = |first: &str, second: &str| {
        judged(&[
            &format!("{linux}={first},{second}"),
            &format!("{mac}=success,skipped"),
        ])
    };
    assert_eq!(pair("success", "skipped").0, 0);
    let (code, output) = pair("failure", "success");
    assert_eq!(code, 0);
    assert!(output.contains("passed only on the second run"), "{output}");
    for (first, second) in [
        ("failure", "failure"),
        ("failure", "skipped"),
        ("failure", "cancelled"),
        ("cancelled", "success"),
        ("cancelled", "skipped"),
        ("skipped", "skipped"),
        ("", ""),
    ] {
        assert_eq!(pair(first, second).0, 1, "{first},{second}");
    }
    // A target that is left out must not pass unnoticed.
    assert_eq!(judged(&[&format!("{linux}=success,skipped")]).0, 1);
    assert_eq!(judged(&[]).0, 1);
}

#[test]
fn closes_the_workflow_with_a_job_that_is_never_skipped() {
    let workflow: Value =
        serde_saphyr::from_str(include_str!("../../../../.github/workflows/check.yml")).unwrap();
    let jobs = &workflow["jobs"];
    let closing = &jobs["benchmark"];
    assert_eq!(closing["name"], "benchmark");
    assert_eq!(closing["if"], "${{ always() }}");
    let gate = closing["steps"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|step| step["run"].as_str())
        .find(|run| run.starts_with("cargo xtask benchmark --gate"))
        .unwrap();
    let measured = [
        ("x86_64-unknown-linux-musl", "ubuntu-24.04", "linux"),
        ("aarch64-apple-darwin", "macos-15", "macos"),
    ];
    let mut artifacts = std::collections::BTreeSet::new();
    for (target, runner, key) in measured {
        let first = format!("benchmark-{key}");
        let second = format!("benchmark-{key}-second");
        let name = format!("benchmark-measure ({target})");
        assert_eq!(jobs[&first]["name"], name.as_str());
        assert_eq!(jobs[&second]["name"], format!("{name} second run").as_str());
        // The second run is a new job that starts only after a failed first run.
        assert_eq!(jobs[&second]["needs"], first.as_str());
        assert_eq!(jobs[&second]["if"], "${{ failure() }}");
        for job in [&first, &second] {
            assert_eq!(jobs[job]["runs-on"], runner);
            assert_eq!(jobs[job]["env"]["TARGET"], target);
            assert!(
                closing["needs"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .any(|need| need == job.as_str())
            );
            // A run that hides its failure would be reported as passed.
            assert_eq!(jobs[job]["continue-on-error"], Value::Null);
            let steps = jobs[job]["steps"].as_array().unwrap();
            assert!(steps.iter().all(|step| step["continue-on-error"].is_null()));
            let upload = steps
                .iter()
                .find(|step| {
                    step["uses"]
                        .as_str()
                        .is_some_and(|uses| uses.starts_with("actions/upload-artifact@"))
                })
                .unwrap();
            assert_eq!(upload["if"], "${{ always() }}");
            let artifact = upload["with"]["name"].as_str().unwrap();
            assert!(
                artifacts.insert(artifact.replace("${{ github.job }}", job)),
                "{artifact}"
            );
        }
        assert_eq!(jobs[&first]["steps"], jobs[&second]["steps"]);
        // Only the second run is named, and the report records the name.
        assert_eq!(jobs[&first]["env"]["BENCHMARK_RUN"], Value::Null);
        assert_eq!(
            jobs[&second]["env"]["BENCHMARK_RUN"],
            "second, after a failed first run"
        );
        let results =
            format!("{target}=${{{{ needs.{first}.result }}}},${{{{ needs.{second}.result }}}}");
        assert!(gate.contains(&results), "{gate}");
    }
}
