use super::*;
use crate::check::tests::Recorder;

fn called(options: &[&str], tools: &mut Recorder) -> (u8, String) {
    let mut out = Vec::new();
    let code = run(Path::new("repository"), options, tools, &mut out);
    (code, String::from_utf8(out).unwrap())
}

#[test]
fn runs_the_target_in_a_release_build_with_the_budget() {
    let mut tools = Recorder::default();

    let (code, _) = called(&["--human-steps", "2"], &mut tools);

    assert_eq!(code, EXIT_PASSED);
    assert_eq!(
        tools.commands,
        ["cargo test --release --package argani --test stage_model --locked -- --nocapture"]
    );
    assert_eq!(
        tools.variables,
        [
            "ARGANI_STAGE_MODEL_HUMAN_STEPS=2",
            "ARGANI_STAGE_MODEL_REPORT=repository/src/target/stage-model-failure.txt",
        ]
    );
}

#[test]
fn a_failing_model_fails_the_command() {
    let mut tools = Recorder {
        failing: Some("stage_model".into()),
        ..Recorder::default()
    };

    assert_eq!(called(&["--human-steps", "0"], &mut tools).0, EXIT_FAILED);
}

#[test]
fn runs_the_conformance_test_after_the_model_with_debug_assertions() {
    let mut tools = Recorder::default();
    let options = ["--human-steps", "2", "--conformance-steps", "1"];

    let (code, _) = called(&options, &mut tools);

    assert_eq!(code, EXIT_PASSED);
    assert_eq!(
        tools.commands,
        [
            "cargo test --release --package argani --test stage_model --locked -- --nocapture",
            "cargo test --release --package argani --test stage_conformance --locked -- --nocapture",
        ]
    );
    assert_eq!(
        tools.variables[2..],
        [
            "ARGANI_STAGE_MODEL_CONFORMANCE_STEPS=1",
            "ARGANI_STAGE_MODEL_REPORT=repository/src/target/stage-model-failure.txt",
            "CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true",
        ]
    );
}

#[test]
fn a_failing_conformance_test_fails_the_command() {
    let mut tools = Recorder {
        failing: Some("stage_conformance".into()),
        ..Recorder::default()
    };
    let options = ["--human-steps", "0", "--conformance-steps", "0"];

    assert_eq!(called(&options, &mut tools).0, EXIT_FAILED);
}

#[test]
fn refuses_what_it_cannot_run() {
    for options in [
        &[][..],
        &["--human-steps", "4"],
        &["--conformance-steps", "1"],
        &["--human-steps", "2", "--conformance-steps", "4"],
    ] {
        let mut tools = Recorder::default();

        let (code, text) = called(options, &mut tools);

        assert_eq!(code, EXIT_CANNOT_RUN);
        assert!(text.contains("give '--human-steps <n>'"), "{text}");
        assert!(tools.commands.is_empty());
    }
}
