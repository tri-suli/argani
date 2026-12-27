//! Runs the checker over the artifact fixtures of `tests/server/fixtures/`.

use std::collections::BTreeSet;
use std::fs;
use std::path::PathBuf;

use argani_messages::{Key, Language, key};

use crate::checker::{
    Artifact, Context, Environment, EvidenceFile, HumanAnswer, Moment, Redacted, Source, Violation,
    check, time_limit, unknown_files,
};

pub(in crate::checker) fn fixtures() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/server/fixtures")
}

pub(in crate::checker) fn read(name: &str) -> Vec<u8> {
    fs::read(fixtures().join(name)).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn text(name: &str) -> String {
    String::from_utf8_lossy(&read(name)).into_owned()
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n.";
const QUOTED: &str = "<header>\n<main>\n<footer>\n</html>\n";

/// The moments in the order of the letters `W`, `A`, `S`, `D` (Done audit), and `T` (time limit change) of [`CASES`].
const MOMENTS: [char; 5] = ['W', 'A', 'S', 'D', 'T'];

/// Rule key, violating fixture, lawful fixture, moments that report the violation.
const CASES: &[(Key, &str, &str, &str)] = &[
    (
        key::FILE_MISSING,
        "task-folder/invalid-missing-plan.md",
        "task-folder/valid-done-task.md",
        "WASD",
    ),
    (
        key::FILE_UNREADABLE,
        "intent/invalid-file-unreadable.md",
        "intent/valid-byte-order-mark-crlf.md",
        "WASD",
    ),
    (
        key::TITLE_INVALID,
        "intent/invalid-front-matter.md",
        "intent/valid-contact-page.md",
        "WASD",
    ),
    (
        key::SECTION_MISSING,
        "intent/invalid-translated-section.md",
        "intent/valid-comments-and-extra-section.md",
        "WASD",
    ),
    (
        key::SECTION_MISSING,
        "spec/invalid-summary-only-in-code-block.md",
        "spec/valid-contact-page.md",
        "WASD",
    ),
    (
        key::SECTION_FORBIDDEN,
        "spec/invalid-criteria-mapping.md",
        "spec/valid-heading-in-code-block.md",
        "WASD",
    ),
    (
        key::SECTION_FORBIDDEN,
        "plan/invalid-proof-section.md",
        "plan/valid-contact-page.md",
        "WASD",
    ),
    (
        key::SECTION_FORBIDDEN,
        "build/invalid-pending-verification.md",
        "build/valid-contact-page.md",
        "WASD",
    ),
    (
        key::STATUS_INVALID,
        "intent/invalid-missing-status.md",
        "intent/valid-approved.md",
        "WASD",
    ),
    (
        key::STATUS_NOT_DRAFT,
        "intent/invalid-status-not-draft.md",
        "intent/valid-contact-page.md",
        "W",
    ),
    (
        key::RISK_INVALID,
        "intent/invalid-missing-risk.md",
        "intent/valid-contact-page.md",
        "WASD",
    ),
    (
        key::DATE_INVALID,
        "intent/invalid-date.md",
        "intent/valid-contact-page.md",
        "WASD",
    ),
    (
        key::CLOSING_LINE_MISSING,
        "intent/invalid-truncated.md",
        "intent/valid-contact-page.md",
        "WASD",
    ),
    (
        key::PLACEHOLDER_LEFT,
        "intent/invalid-placeholder.md",
        "intent/valid-comments-and-extra-section.md",
        "WASD",
    ),
    (
        key::AC_SHAPE_INVALID,
        "intent/invalid-criterion-shape.md",
        "intent/valid-checked-box.md",
        "WASD",
    ),
    (
        key::AC_NUMBERING_INVALID,
        "intent/invalid-criterion-numbering.md",
        "intent/valid-contact-page.md",
        "WASD",
    ),
    (
        key::AC_VERIFY_IN_INTENT,
        "intent/invalid-verify-in-criterion.md",
        "intent/valid-checked-box.md",
        "WASD",
    ),
    (
        key::AC_COUNT_OVER_LIMIT,
        "intent/invalid-eleven-criteria.md",
        "intent/valid-ten-criteria.md",
        "WASD",
    ),
    (
        key::QUESTION_COUNT_INVALID,
        "intent/invalid-four-questions.md",
        "intent/valid-three-questions.md",
        "WASD",
    ),
    (
        key::QUESTION_CHOICE_INVALID,
        "intent/invalid-choice.md",
        "intent/valid-three-questions.md",
        "WASD",
    ),
    (
        key::QUESTION_INVALID,
        "intent/invalid-question-context.md",
        "intent/valid-none-bullet.md",
        "WASD",
    ),
    (
        key::RETURN_LINE_INVALID,
        "intent/invalid-return-line.md",
        "intent/valid-return-line.md",
        "WASD",
    ),
    (
        key::VERIFICATION_ENTRY_MISSING,
        "verification/invalid-missing-entry.md",
        "verification/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::AC_CLAIM_CHANGED,
        "verification/invalid-changed-claim.md",
        "verification/valid-extra-spaces-in-claim.md",
        "WASD",
    ),
    (
        key::VERIFICATION_ORDER_INVALID,
        "verification/invalid-entry-order.md",
        "verification/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::VERIFICATION_REASONING_INVALID,
        "verification/invalid-reasoning.md",
        "verification/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::AC_METHOD_INVALID,
        "verification/invalid-two-methods.md",
        "verification/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::AC_HUMAN_REASON_INVALID,
        "verification/invalid-human-reason.md",
        "verification/valid-human-action.md",
        "WASD",
    ),
    (
        key::AC_HUMAN_ACTION_INVALID,
        "verification/invalid-searched.md",
        "verification/valid-human-action.md",
        "WASD",
    ),
    (
        key::AC_VERIFY_MANUAL,
        "verification/invalid-manual-method.md",
        "verification/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::AC_VERIFY_MISSING,
        "verification/invalid-empty-check.md",
        "verification/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::AC_CHECK_NAMES_HUMAN,
        "verification/invalid-check-names-human.md",
        "verification/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::AC_EVIDENCE_KIND_INVALID,
        "verification/invalid-evidence-kind.md",
        "verification/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::AC_COMMAND_NOT_FOUND,
        "verification/invalid-unknown-program.md",
        "verification/valid-listed-script.md",
        "WA",
    ),
    (
        key::AC_COMMAND_UNPARSABLE,
        "verification/invalid-unclosed-quote.md",
        "verification/valid-environment-assignment.md",
        "WASD",
    ),
    (
        key::SCREENSHOT_TOOL_NOT_FOUND,
        "verification/invalid-screenshot-without-tool.md",
        "verification/valid-command-and-agent-check.md",
        "WA",
    ),
    (
        key::BUILD_OUTPUT_MISSING,
        "build/invalid-without-output-block.md",
        "build/valid-contact-page.md",
        "WASD",
    ),
    (
        key::VERDICT_INVALID,
        "review/invalid-verdict.md",
        "review/valid-pass.md",
        "WASD",
    ),
    (
        key::FINDING_INVALID,
        "review/invalid-finding.md",
        "review/valid-changes.md",
        "WASD",
    ),
    (
        key::ROUND_LINE_INVALID,
        "decision/invalid-round-line.md",
        "decision/valid-approve.md",
        "WASD",
    ),
    (
        key::ROUND_LINE_INVALID,
        "acceptance/invalid-round-line.md",
        "acceptance/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::ESCALATE_QUESTION_MISSING,
        "decision/invalid-escalate-without-question.md",
        "decision/valid-escalate.md",
        "WASD",
    ),
    (
        key::ACCEPTANCE_ENTRY_MISSING,
        "acceptance/invalid-missing-entry.md",
        "acceptance/valid-unanswered-human-action.md",
        "WASD",
    ),
    (
        key::ACCEPTANCE_CLAIM_MISMATCH,
        "acceptance/invalid-claim.md",
        "acceptance/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::ACCEPTANCE_RESULT_INVALID,
        "acceptance/invalid-exit-code.md",
        "acceptance/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::EVIDENCE_MISSING,
        "acceptance/invalid-missing-evidence.md",
        "acceptance/valid-failed-check-without-evidence.md",
        "WASD",
    ),
    (
        key::EVIDENCE_FILE_MISSING,
        "acceptance/invalid-missing-evidence-file.md",
        "acceptance/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::EVIDENCE_FILE_INVALID,
        "acceptance/invalid-evidence-content.md",
        "acceptance/valid-command-and-agent-check.md",
        "WD",
    ),
    (
        key::EVIDENCE_FILE_TOO_LARGE,
        "acceptance/invalid-evidence-too-large.md",
        "acceptance/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::EVIDENCE_FILE_NAME_INVALID,
        "acceptance/invalid-evidence-name.md",
        "acceptance/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::EVIDENCE_FILE_ORPHAN,
        "acceptance/invalid-evidence-orphan.md",
        "acceptance/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::EVIDENCE_OUTPUT_TOO_LARGE,
        "acceptance/invalid-output-too-long.md",
        "acceptance/valid-long-output-with-log.md",
        "WASD",
    ),
    (
        key::EVIDENCE_QUOTE_MISMATCH,
        "acceptance/invalid-quote.md",
        "acceptance/valid-command-and-agent-check.md",
        "W",
    ),
    (
        key::EVIDENCE_HUMAN_MISMATCH,
        "acceptance/invalid-human-result.md",
        "acceptance/valid-human-answer.md",
        "WASD",
    ),
    (
        key::ACCEPTANCE_DEVIATION_INVALID,
        "acceptance/invalid-deviation.md",
        "acceptance/valid-command-and-agent-check.md",
        "WASD",
    ),
    (
        key::SPEC_BEFORE_INVALID,
        "spec-check/invalid-changed-list.md",
        "spec-check/valid-spec-cause.md",
        "W",
    ),
    (
        key::SPEC_CHECK_INVALID,
        "spec-check/invalid-cause.md",
        "spec-check/valid-implementation-cause.md",
        "WASD",
    ),
    (
        key::RETURN_INVALID,
        "return/invalid-problems.md",
        "return/valid-intent-return.md",
        "WASD",
    ),
    (
        key::RETURN_NOT_ALLOWED,
        "return/invalid-after-spec.md",
        "return/valid-intent-return.md",
        "W",
    ),
    (
        key::UNKNOWN_FILE,
        "task-folder/invalid-unknown-file.md",
        "task-folder/valid-done-task.md",
        "D",
    ),
    (
        key::TIME_LIMIT_INVALID,
        "time-limit/invalid-duration.md",
        "time-limit/valid-two-changes.md",
        "T",
    ),
];

/// Checks one fixture at `moment` with the task around it that its name calls for.
fn run(fixture: &str, moment: char) -> Vec<Violation> {
    let (folder, name) = fixture.split_once('/').unwrap_or_default();
    let has = |part: &str| name.contains(part);
    let content = read(fixture);
    match folder {
        "task-folder" if has("missing-plan") => {
            return at(moment, |moment| {
                check(&Artifact::Plan, Source::Missing, &Context::EMPTY, moment)
            });
        }
        // A listing of the task folder.
        "task-folder" => {
            let listing = text(fixture);
            let files: Vec<&str> = listing.lines().collect();
            return at(moment, |moment| unknown_files(&files, moment));
        }
        // The time limit action has its own entry point, which no artifact check reaches.
        "time-limit" if moment == 'T' => {
            return text(fixture)
                .lines()
                .filter_map(|line| line.strip_prefix("To: "))
                .filter_map(time_limit)
                .collect();
        }
        "time-limit" => return Vec::new(),
        _ => {}
    }
    let artifact = match folder {
        "intent" => Artifact::Intent,
        "spec" => Artifact::Spec,
        "verification" => Artifact::Verification,
        "plan" => Artifact::Plan,
        "build" => Artifact::Build,
        "decision" => Artifact::Decision,
        "review" => Artifact::Review {
            round: 1,
            checklist: "code".to_owned(),
        },
        "acceptance" => Artifact::Acceptance { round: 1 },
        "spec-check" => Artifact::SpecCheck { round: 1 },
        "return" => Artifact::Return {
            gate: crate::checker::Gate::Intent,
            number: 1,
        },
        other => panic!("no artifact for the folder {other}"),
    };

    let intent = text("intent/valid-contact-page.md");
    let spec = text("spec/valid-contact-page.md");
    let spec_approved = spec.replace("Status: draft", "Status: approved by argani on 2026-12-03");
    let human = has("human-answer") || has("human-result") || has("unanswered");
    let verification = text(if human {
        "verification/valid-human-action.md"
    } else {
        "verification/valid-command-and-agent-check.md"
    });
    let verification_before = if has("implementation") {
        verification.clone()
    } else {
        verification.replace("tata letak yang sama", "tata letak lain")
    };

    let task_files: &[&str] = match () {
        () if has("return-line") => &["returns/intent-1.md", "returns/intent-2.md"],
        () if has("after-spec") => &["intent.md", "spec.md"],
        () if folder == "decision" => &["review/round-2/review-code.md"],
        () => &["intent.md"],
    };

    let too_large = 6 * 1024 * 1024;
    let screenshot = EvidenceFile {
        path: "evidence/ac-2-halaman-kontak.png",
        size: 9,
        content: Some(PNG),
    };
    let log = EvidenceFile {
        path: "evidence/ac-1-output.log",
        size: 3,
        content: Some(b"ok\n"),
    };
    let evidence: Vec<EvidenceFile<'_>> = match () {
        () if has("evidence-content") => vec![EvidenceFile {
            content: Some(b"GIF89a"),
            ..screenshot
        }],
        () if has("too-large") => vec![EvidenceFile {
            size: too_large,
            ..screenshot
        }],
        () if has("evidence-name") => vec![EvidenceFile {
            path: "evidence/ac-3-halaman.png",
            ..screenshot
        }],
        () if has("orphan") => vec![
            screenshot,
            EvidenceFile {
                path: "evidence/ac-2-sisa.log",
                ..log
            },
        ],
        () if has("output") => vec![screenshot, log],
        () if human
            || has("missing-entry")
            || has("without-evidence")
            || name == "invalid-missing-evidence.md" =>
        {
            vec![]
        }
        () => vec![screenshot],
    };
    let answers: &[HumanAnswer<'_>] = if has("unanswered") || !human {
        &[]
    } else {
        &[HumanAnswer {
            visit: 2,
            criterion: 2,
            passed: false,
            note: "/health menjawab 502 setelah restart",
        }]
    };

    let context = Context {
        intent: &intent,
        spec: if folder == "spec-check" {
            &spec
        } else {
            &spec_approved
        },
        verification: &verification,
        spec_before: Some(&spec_approved),
        verification_before: Some(&verification_before),
        task_files,
        evidence: &evidence,
        answers,
        ..Context::EMPTY
    };
    // The rules that stage and audit apply only to a draft spec.
    let context = if folder == "verification" {
        Context {
            spec: &spec,
            ..context
        }
    } else {
        context
    };

    let environment = Environment {
        program_exists: &|program| ["npm", "pytest"].contains(&program),
        screenshot_tool: !has("without-tool"),
        recorded_criteria: &[2],
        working_file: &|path| {
            (path == "src/pages/contact.html").then(|| Redacted(QUOTED.to_owned()))
        },
    };
    match moment_of(moment, &environment) {
        Some(moment) => check(&artifact, Source::Bytes(&content), &context, moment),
        None => Vec::new(),
    }
}

/// The moment of a letter of [`MOMENTS`]; `T` is no moment of an artifact check.
fn moment_of<'a>(letter: char, environment: &'a Environment<'a>) -> Option<Moment<'a>> {
    match letter {
        'W' => Some(Moment::Write(environment)),
        'A' => Some(Moment::Action(environment)),
        'S' => Some(Moment::Stage),
        'D' => Some(Moment::Audit),
        _ => None,
    }
}

/// Runs a check that needs no file of the working directory.
fn at(letter: char, check: impl FnOnce(Moment<'_>) -> Vec<Violation>) -> Vec<Violation> {
    let environment = Environment {
        program_exists: &|_| true,
        screenshot_tool: true,
        recorded_criteria: &[],
        working_file: &|_| None,
    };
    moment_of(letter, &environment).map_or_else(Vec::new, check)
}

fn keys(found: &[Violation]) -> BTreeSet<&'static str> {
    found.iter().map(|violation| violation.key.name()).collect()
}

// req: FR-ART-019 AC 3, NFR-ART-005
#[test]
fn reports_each_rule_exactly_at_its_moments() {
    for (rule, invalid, valid, moments) in CASES {
        for moment in MOMENTS {
            // A missing file and a time limit are checked outside the four moments.
            let expected: BTreeSet<&str> = moments
                .contains(moment)
                .then_some(rule.name())
                .into_iter()
                .collect();
            assert_eq!(
                keys(&run(invalid, moment)),
                expected,
                "{invalid} at {moment}"
            );
            // A lawful file breaks no rule at any moment; an approved status is not the writer's.
            if !valid.contains("approved") || moment != 'W' {
                assert_eq!(run(valid, moment), [], "{valid} at {moment}");
            }
        }
    }
}

/// The keys of the catalog entries of kind `violation`, one `"<key>": {` and `"kind"` pair each.
fn catalog_violation_keys() -> BTreeSet<String> {
    let path = fixtures().join("../../../crates/argani-messages/resources/messages/en.json");
    let catalog = fs::read_to_string(path).unwrap_or_default();
    let lines: Vec<&str> = catalog.lines().map(str::trim).collect();
    lines
        .windows(2)
        .filter(|pair| pair[1] == r#""kind": "violation","#)
        .filter_map(|pair| Some(pair[0].strip_prefix('"')?.split_once('"')?.0.to_owned()))
        .collect()
}

// req: NFR-ART-005
#[test]
fn has_a_case_for_every_rule_key_of_the_catalog() {
    let covered: BTreeSet<String> = CASES.iter().map(|case| case.0.name().to_owned()).collect();
    assert_eq!(covered, catalog_violation_keys());
}

// req: NFR-ART-004
#[test]
fn describes_every_violation_in_both_languages() {
    for (rule, invalid, _, moments) in CASES {
        let found = run(invalid, moments.chars().next().unwrap_or('W'));
        assert!(!found.is_empty(), "{invalid}");
        for violation in &found {
            let [english, indonesian] =
                [Language::En, Language::Id].map(|language| violation.message(language));
            assert!(
                !english.is_empty() && !indonesian.is_empty(),
                "{}",
                rule.name()
            );
            assert_ne!(english, indonesian, "{}", rule.name());
            // Every message knows where it happened and has no place left to fill.
            assert!(!violation.file.is_empty(), "{}", rule.name());
            for (name, _) in &violation.values {
                let unfilled = format!("{{{name}}}");
                assert!(!english.contains(&unfilled), "{english}");
                assert!(!indonesian.contains(&unfilled), "{indonesian}");
            }
        }
    }
}

// req: NFR-ART-005
#[test]
fn every_artifact_fixture_is_named_valid_or_invalid_and_behaves_so() {
    let folders = [
        "intent",
        "spec",
        "verification",
        "plan",
        "build",
        "review",
        "acceptance",
        "decision",
        "spec-check",
        "return",
    ];
    for folder in folders {
        for file in fs::read_dir(fixtures().join(folder))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = format!("{folder}/{}", file.file_name().to_string_lossy());
            let found = run(&name, 'S');
            if name.contains("/valid-") {
                assert_eq!(found, [], "{name}");
            } else {
                assert!(name.contains("/invalid-"), "{name}");
                assert!(!run(&name, 'W').is_empty(), "{name}");
            }
        }
    }
}

/// A thousand rounds over the fixtures of the rules: the violations are the same each time.
#[test]
fn reports_the_same_a_thousand_times_over_the_fixtures() {
    let mut names: Vec<&str> = CASES
        .iter()
        .flat_map(|(_, invalid, valid, _)| [*invalid, *valid])
        .collect();
    names.sort_unstable();
    names.dedup();
    let round = || names.iter().map(|name| run(name, 'S')).collect::<Vec<_>>();
    let first = round();
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| (0..250).for_each(|_| assert_eq!(round(), first)));
        }
    });
}
