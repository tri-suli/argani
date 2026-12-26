//! The artifact checker on one file, with fixed companion files for the rules that compare.

use argani_core::checker::{
    Artifact, Context, DEFAULT_CRITERIA_LIMIT, Environment, EvidenceFile, HumanAnswer, Moment,
    Source, check, has_verdict, status,
};

use super::repeatable;

const INTENT: &str = include_str!("../../../fixtures/intent/valid-contact-page.md");
const SPEC: &str = include_str!("../../../fixtures/spec/valid-contact-page.md");
const VERIFICATION: &str =
    include_str!("../../../fixtures/verification/valid-command-and-agent-check.md");

/// Checks `data` as `artifact` at every moment.
pub fn read(data: &[u8], artifact: &Artifact) {
    let evidence = [EvidenceFile {
        path: "evidence/ac-1-output.log",
        size: 3,
        content: Some(b"ok\n"),
    }];
    let answers = [HumanAnswer {
        visit: 1,
        criterion: 1,
        passed: true,
        note: "",
    }];
    let context = Context {
        intent: INTENT,
        spec: SPEC,
        verification: VERIFICATION,
        spec_before: Some(SPEC),
        verification_before: Some(VERIFICATION),
        task_files: &["request.md", "intent.md", "spec.md", "verification.md"],
        criteria_limit: DEFAULT_CRITERIA_LIMIT,
        human_reasons: &[],
        evidence: &evidence,
        answers: &answers,
    };
    let environment = Environment {
        program_exists: &|_| true,
        screenshot_tool: true,
        recorded_criteria: &[1],
        working_file: &|_| None,
    };
    repeatable(|| {
        [
            Moment::Write(&environment),
            Moment::Action(&environment),
            Moment::Stage,
            Moment::Audit,
        ]
        .map(|moment| check(artifact, Source::Bytes(data), &context, moment))
    });
    if let Ok(text) = std::str::from_utf8(data) {
        repeatable(|| (has_verdict(text, &["PASS", "CHANGES"]), status(text)));
    }
}
