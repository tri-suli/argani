use std::path::Path;

use tempfile::TempDir;

use super::*;
use crate::check::tests::Recorder;

const COVERAGE: &str =
    "rustup run nightly-2026-12-25 cargo llvm-cov --workspace --exclude xtask --branch --locked";
const WINDOWS: &str = "cargo check --locked --target x86_64-pc-windows-msvc";
const MODELS: &str =
    "cargo test --release --package argani --test stage_model --locked -- --nocapture";
const CONFORMANCE: &str =
    "cargo test --release --package argani --test stage_conformance --locked -- --nocapture";
const NOT_YET: [(&str, u8); 1] = [("office-load", 5)];

const FUZZ_VERSION: &str = "cargo fuzz --version";
const BUILD: &str = "rustup run nightly-2026-12-25 cargo fuzz build --fuzz-dir tests/server/fuzz ";
const RUN_INTENT: &str = "rustup run nightly-2026-12-25 cargo fuzz run --fuzz-dir \
    tests/server/fuzz intent_parser tests/server/fuzz/corpus/intent_parser \
    tests/server/fixtures/intent -- -max_total_time=1000 -timeout=1 -rss_limit_mb=512";

/// A repository whose fuzz workspace has two targets, and a `cargo fuzz` of the given version.
fn fuzzed(version: &str, failing: Option<&str>) -> (TempDir, Recorder) {
    let root = TempDir::new().unwrap();
    let source = root.path().join("src/tests/server");
    for folder in ["fuzz", "fixtures/intent", "fixtures/spec-check"] {
        std::fs::create_dir_all(source.join(folder)).unwrap();
    }
    std::fs::write(
        source.join("fuzz/Cargo.toml"),
        "[[bin]]\nname = \"intent_parser\"\n[[bin]]\nname = \"spec_check_parser\"\n",
    )
    .unwrap();
    std::fs::create_dir(root.path().join("src/target")).unwrap();
    let mut tools = Recorder {
        failing: failing.map(str::to_owned),
        writes: Some((
            root.path().join("src/target/fuzz-cpu-time.txt"),
            "0m0.01s 0m0.00s\n15m9.500000s 0m1.25s\n",
        )),
        ..Recorder::default()
    };
    let version = format!("cargo-fuzz {version}\n");
    tools.outputs.insert(FUZZ_VERSION.into(), version);
    for target in ["intent_parser", "spec_check_parser"] {
        tools
            .outputs
            .insert(format!("{BUILD}{target}"), String::new());
    }
    (root, tools)
}

fn output(root: &Path, part: Option<&str>, tools: &mut Recorder) -> (u8, String) {
    let mut out = Vec::new();
    let code = run(root, part, None, None, tools, &mut out);
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn measures_branch_coverage_with_the_pinned_nightly_toolchain() {
    let mut tools = Recorder::default();
    let (code, text) = output(
        Path::new("/repository"),
        Some("branch-coverage"),
        &mut tools,
    );
    assert_eq!(code, 0, "{text}");
    assert_eq!(tools.commands, [COVERAGE]);
}

#[test]
fn checks_the_product_for_the_windows_target() {
    let mut tools = Recorder::default();
    let (code, text) = output(Path::new("/repository"), Some("windows-build"), &mut tools);
    assert_eq!(code, 0, "{text}");
    assert_eq!(tools.commands, [WINDOWS]);
}

#[test]
fn explores_the_model_up_to_three_human_steps_and_conforms_up_to_two() {
    let mut tools = Recorder::default();
    let (code, text) = output(Path::new("/repository"), Some("models"), &mut tools);
    assert_eq!(code, 0, "{text}");
    assert_eq!(tools.commands, [MODELS, CONFORMANCE]);
    assert_eq!(
        tools.variables,
        [
            "ARGANI_STAGE_MODEL_HUMAN_STEPS=3",
            "ARGANI_STAGE_MODEL_REPORT=/repository/src/target/stage-model-failure.txt",
            "ARGANI_STAGE_MODEL_CONFORMANCE_STEPS=2",
            "ARGANI_STAGE_MODEL_REPORT=/repository/src/target/stage-model-failure.txt",
            "CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true",
        ]
    );
}

#[test]
fn runs_the_full_loads_of_both_packages() {
    let mut tools = Recorder::default();
    let (code, text) = output(Path::new("/repository"), Some("concurrency"), &mut tools);
    assert_eq!(code, 0, "{text}");
    assert_eq!(
        tools.commands,
        [
            "cargo test --locked --package argani --test concurrency -- --ignored --show-output",
            "cargo test --locked --package argani-core --lib long_commands -- --ignored --show-output",
        ]
    );
}

#[test]
fn fuzzes_every_target_for_15_minutes_of_cpu_time_from_its_fixtures() {
    let (root, mut tools) = fuzzed("0.13.2", None);
    let (code, text) = output(root.path(), Some("fuzzing"), &mut tools);
    assert_eq!(code, 0, "{text}");
    let [first, second] = tools.commands.as_slice() else {
        panic!("{:?}", tools.commands);
    };
    assert!(text.contains("no target before release phase 5"), "{text}");
    assert!(first.starts_with("sh -c "), "{first}");
    assert!(first.ends_with(RUN_INTENT), "{first}");
    assert!(
        text.contains("nightly: intent_parser: 911 s of CPU time"),
        "{text}"
    );
    assert!(
        second.contains("spec_check_parser tests/server/fuzz/corpus/spec_check_parser tests/server/fixtures/spec-check -- "),
        "{second}"
    );
}

#[test]
fn fuzzes_the_other_targets_after_a_finding() {
    let (root, mut tools) = fuzzed("0.13.2", Some("intent_parser"));
    let (code, text) = output(root.path(), Some("fuzzing"), &mut tools);
    assert_eq!(code, 1, "{text}");
    assert_eq!(tools.commands.len(), 2, "{text}");
    assert!(text.contains("nightly: intent_parser: failed"), "{text}");
}

#[test]
fn fails_a_target_that_got_too_little_cpu_time_or_an_unknown_one() {
    for (times, message) in [
        (
            "0m0s 0m0s\n15m0.0s 0m9.4s\n",
            "909 s of CPU time, at least 910 s are needed",
        ),
        ("0m0s 0m0s\n", "the CPU time could not be read"),
    ] {
        let (root, mut tools) = fuzzed("0.13.2", None);
        tools.writes.as_mut().unwrap().1 = times;
        let (code, text) = output(root.path(), Some("fuzzing"), &mut tools);
        assert_eq!(code, 1, "{text}");
        assert_eq!(tools.commands.len(), 2, "{text}");
        assert!(text.contains(message), "{text}");
    }
}

#[test]
fn refuses_another_version_of_cargo_fuzz() {
    let (root, mut tools) = fuzzed("0.12.0", None);
    let (code, text) = output(root.path(), Some("fuzzing"), &mut tools);
    assert_eq!(code, 1, "{text}");
    assert!(tools.commands.is_empty(), "{:?}", tools.commands);
    assert!(text.contains("'0.13.2' is required"), "{text}");
}

#[test]
fn audits_the_dependencies_with_the_stage_of_the_pull_request_check() {
    let root = TempDir::new().unwrap();
    let mut tools = Recorder::complete(root.path());
    let (code, text) = output(root.path(), Some("dependency-audit"), &mut tools);
    // This repository is empty, so the stage fails, and the part must say so.
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("nightly: dependency-audit: failed"), "{text}");
    for command in ["cargo deny", "npm audit"] {
        assert!(
            tools.commands.iter().any(|line| line.starts_with(command)),
            "{command}: {text}"
        );
    }
}

#[test]
fn prints_the_parts_that_have_no_object_yet() {
    for (part, phase) in NOT_YET {
        let mut tools = Recorder::default();
        let (code, text) = output(Path::new("/repository"), Some(part), &mut tools);
        assert_eq!(code, 2, "{text}");
        assert!(tools.commands.is_empty());
        assert!(
            text.contains(&format!(
                "nightly: {part}: not available before release phase {phase}"
            )),
            "{text}"
        );
    }
}

#[test]
fn runs_every_part_and_fails_when_one_fails() {
    let root = TempDir::new().unwrap();
    let mut tools = Recorder::complete(root.path());
    tools.failing = Some("rustup".into());
    let (code, text) = output(root.path(), None, &mut tools);
    assert_eq!(code, 1, "{text}");
    for command in ["cargo deny", COVERAGE, WINDOWS, MODELS] {
        assert!(
            tools.commands.iter().any(|line| line.starts_with(command)),
            "{command}: {text}"
        );
    }
    for (part, phase) in NOT_YET {
        assert!(text.contains(&format!(
            "nightly: {part}: not available before release phase {phase}"
        )));
    }
    assert!(text.contains("nightly: branch-coverage: failed"), "{text}");
    assert!(
        text.contains("rustup toolchain install nightly-2026-12-25"),
        "{text}"
    );
    assert!(text.contains("nightly: windows-build: passed"), "{text}");
}

#[test]
fn rejects_an_unknown_part() {
    let mut tools = Recorder::default();
    let (code, text) = output(Path::new("/repository"), Some("everything"), &mut tools);
    assert_eq!(code, 2);
    assert!(
        text.contains("dependency-audit, branch-coverage, windows-build, models, fuzzing"),
        "{text}"
    );
}

#[test]
fn fails_when_the_windows_build_fails() {
    let mut tools = Recorder {
        failing: Some("cargo check".into()),
        ..Recorder::default()
    };
    let (code, text) = output(Path::new("/repository"), Some("windows-build"), &mut tools);
    assert_eq!(code, 1, "{text}");
    assert!(text.contains("nightly: windows-build: failed"), "{text}");
}

const LIST: &str = "gh issue list --label ci-failure --state open --limit 200 --json number,title";
const LOG: &str = "https://example.test/runs/7";

/// Runs `part` with issue reporting, against a `gh` that knows the given open issues.
fn reported(part: &str, issues: Option<&str>, failing: &str) -> (u8, String, Vec<String>) {
    let mut tools = Recorder {
        failing: Some(failing.into()),
        ..Recorder::default()
    };
    tools
        .outputs
        .insert("git rev-parse HEAD".into(), "abc123\n".into());
    if let Some(issues) = issues {
        tools.outputs.insert(LIST.into(), issues.into());
    }
    let mut out = Vec::new();
    let code = run(
        Path::new("/repository"),
        Some(part),
        None,
        Some(LOG),
        &mut tools,
        &mut out,
    );
    let commands = tools
        .commands
        .into_iter()
        .filter(|line| line.starts_with("gh "))
        .collect();
    (code, String::from_utf8(out).unwrap(), commands)
}

#[test]
fn opens_an_issue_for_a_failed_part() {
    let other = r#"[{"number": 3, "title": "nightly: branch-coverage failed"}]"#;
    let (code, text, commands) = reported("windows-build", Some(other), "cargo check");
    assert_eq!(code, 1, "{text}");
    let [create] = commands.as_slice() else {
        panic!("{commands:?}");
    };
    let start = "gh issue create --label ci-failure --title nightly: windows-build failed --body ";
    assert!(create.starts_with(start), "{create}");
    for input in ["abc123", "cargo xtask nightly --part windows-build", LOG] {
        assert!(create.contains(input), "{input}: {create}");
    }
}

#[test]
fn updates_the_open_issue_of_a_part_instead_of_opening_another() {
    let open = r#"[{"number": 8, "title": "nightly: windows-build failed"}]"#;
    let (_, _, commands) = reported("windows-build", Some(open), "cargo check");
    let [comment] = commands.as_slice() else {
        panic!("{commands:?}");
    };
    assert!(
        comment.starts_with("gh issue comment 8 --body "),
        "{comment}"
    );
    assert!(comment.contains("abc123"), "{comment}");
}

#[test]
fn files_no_issue_for_a_part_that_passed() {
    let (code, _, commands) = reported("windows-build", Some("[]"), "nothing");
    assert_eq!(code, 0);
    assert!(commands.is_empty(), "{commands:?}");
}

#[test]
fn says_when_the_issue_cannot_be_filed() {
    // Without the list there is no telling whether the issue exists, so none is created.
    let (code, text, commands) = reported("windows-build", None, "cargo check");
    assert_eq!(code, 1);
    assert!(commands.is_empty(), "{commands:?}");
    assert!(
        text.contains("the issue for 'windows-build' was not filed"),
        "{text}"
    );
    let (_, text, _) = reported("windows-build", Some("[]"), "");
    assert!(
        text.contains("the issue for 'windows-build' was not filed"),
        "{text}"
    );
}

/// Runs `part` with issue reporting and returns the `gh issue create` commands.
fn created(root: &Path, part: &str, tools: &mut Recorder) -> Vec<String> {
    for (command, answer) in [("git rev-parse HEAD", "abc123\n"), (LIST, "[]")] {
        tools.outputs.insert(command.into(), answer.into());
    }
    let mut out = Vec::new();
    run(root, Some(part), None, Some(LOG), tools, &mut out);
    let commands = tools.commands.iter();
    commands
        .filter(|line| line.starts_with("gh issue create "))
        .cloned()
        .collect()
}

#[test]
fn the_issue_of_a_fuzz_target_quotes_the_input_that_broke_it() {
    let (root, mut tools) = fuzzed("0.13.2", Some("intent_parser"));
    let artifacts = root
        .path()
        .join("src/tests/server/fuzz/artifacts/intent_parser");
    std::fs::create_dir_all(&artifacts).unwrap();
    tools.writes = Some((artifacts.join("crash-1"), "Q0:\n"));
    // The other target leaves no CPU time here and gets an issue of its own.
    let create = &created(root.path(), "fuzzing", &mut tools)[0];
    assert!(
        create.contains("--title nightly: fuzzing intent_parser failed"),
        "{create}"
    );
    assert!(create.contains("Input crash-1: Q0:\\n"), "{create}");
}

#[test]
fn the_issue_of_the_models_holds_what_the_run_reported() {
    let root = TempDir::new().unwrap();
    let report = root.path().join(stage_model::REPORT);
    std::fs::create_dir_all(report.parent().unwrap()).unwrap();
    let mut tools = Recorder {
        failing: Some("stage_model".into()),
        writes: Some((report, "P-4 broken after: intake")),
        ..Recorder::default()
    };
    let [create] = &created(root.path(), "models", &mut tools)[..] else {
        panic!("{:?}", tools.commands);
    };
    assert!(create.contains("P-4 broken after: intake"), "{create}");
}

#[test]
fn files_the_issue_of_a_target_before_the_next_one_runs() {
    let (root, mut tools) = fuzzed("0.13.2", Some("intent_parser"));
    created(root.path(), "fuzzing", &mut tools);
    let order: Vec<bool> = tools
        .commands
        .iter()
        .map(|line| line.starts_with("gh issue create "))
        .collect();
    assert_eq!(order, [false, true, false], "{:?}", tools.commands);
}

#[test]
fn every_target_is_in_exactly_one_group() {
    for (group, target) in [("1/2", "intent_parser "), ("2/2", "spec_check_parser ")] {
        let (root, mut tools) = fuzzed("0.13.2", None);
        let mut out = Vec::new();
        let code = run(
            root.path(),
            Some("fuzzing"),
            Some(group),
            None,
            &mut tools,
            &mut out,
        );
        assert_eq!(code, 0);
        let [only] = tools.commands.as_slice() else {
            panic!("{:?}", tools.commands);
        };
        assert!(only.contains(target), "{group}: {only}");
    }
}

#[test]
fn refuses_a_group_that_does_not_exist() {
    for group in ["0/3", "4/3", "1", "a/b"] {
        let mut tools = Recorder::default();
        let mut out = Vec::new();
        let code = run(
            Path::new("/repository"),
            Some("fuzzing"),
            Some(group),
            None,
            &mut tools,
            &mut out,
        );
        assert_eq!(code, 2, "{group}");
        assert!(tools.commands.is_empty());
    }
}

#[test]
fn a_target_that_does_not_build_says_so_and_is_not_run() {
    let (root, mut tools) = fuzzed("0.13.2", None);
    let home = std::env::home_dir().unwrap();
    let error = format!(
        "error[E0425]: cannot find value\n --> {}/src/lib.rs:1:20\n --> {}/.cargo/dep.rs:2:1",
        root.path().display(),
        home.display()
    );
    let result = (101, String::new(), error);
    tools
        .results
        .insert(format!("{BUILD}intent_parser"), result);
    let [create] = &created(root.path(), "fuzzing", &mut tools)[..] else {
        panic!("{:?}", tools.commands);
    };
    assert!(create.contains("did not build"), "{create}");
    assert!(create.contains("error[E0425]"), "{create}");
    assert!(!create.contains("Input "), "{create}");
    assert!(create.contains("--> ./src/lib.rs:1:20"), "{create}");
    assert!(create.contains("--> ~/.cargo/dep.rs:2:1"), "{create}");
    let runs = tools.commands.iter();
    assert_eq!(
        runs.filter(|line| line.contains("fuzz run")).count(),
        1,
        "{:?}",
        tools.commands
    );
}

#[test]
fn targets_that_do_not_build_share_one_issue() {
    let (root, mut tools) = fuzzed("0.13.2", None);
    for target in ["intent_parser", "spec_check_parser"] {
        let result = (101, String::new(), "error: shared".into());
        tools.results.insert(format!("{BUILD}{target}"), result);
    }
    let [create] = &created(root.path(), "fuzzing", &mut tools)[..] else {
        panic!("{:?}", tools.commands);
    };
    assert!(
        create.contains("--title nightly: fuzzing build failed"),
        "{create}"
    );
}
