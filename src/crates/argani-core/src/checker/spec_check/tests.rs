use super::{Context, Document, Moment, Report, check};
use crate::checker::Environment;

const SPEC: &str = "Status: draft\nbody\n";
const APPROVED: &str = "Status: approved by argani on 2026-12-04\nbody\n";
const VERIFICATION: &str = "new\n";

struct Case<'a> {
    head: &'a str,
    changes: &'a str,
    spec: &'a str,
    spec_before: Option<&'a str>,
    verification_before: Option<&'a str>,
}

const LAWFUL: Case<'static> = Case {
    head: "Round: 1\nCause: spec\nChanged: verification.md\nReason: the layout test was too narrow",
    changes: "- verification.md AC-2: method",
    spec: SPEC,
    spec_before: Some(APPROVED),
    verification_before: Some("old\n"),
};

fn found(case: &Case<'_>, writing: bool) -> Vec<(&'static str, String)> {
    let context = Context {
        spec: case.spec,
        spec_before: case.spec_before,
        verification: VERIFICATION,
        verification_before: case.verification_before,
        ..Context::EMPTY
    };
    let environment = Environment {
        program_exists: &|_| true,
        screenshot_tool: true,
        recorded_criteria: &[],
        working_file: &|_| None,
    };
    let moment = if writing {
        Moment::Write(&environment)
    } else {
        Moment::Stage
    };
    let content = format!("{}\n## Changes\n{}\n", case.head, case.changes);
    let mut report = Report::new("review/round-1/spec-check.md".to_owned());
    check(1, &Document::read(&content), &context, moment, &mut report);
    report
        .found
        .iter()
        .map(|v| (v.key.name(), v.message(argani_messages::Language::En)))
        .collect()
}

fn keys(case: &Case<'_>, writing: bool) -> Vec<&'static str> {
    found(case, writing)
        .into_iter()
        .map(|(key, _)| key)
        .collect()
}

const IMPLEMENTATION: Case<'static> = Case {
    head: "Round: 1\nCause: implementation\nChanged: none\nReason: the label is missing",
    changes: "None",
    verification_before: Some(VERIFICATION),
    ..LAWFUL
};

#[test]
fn passes_both_lawful_causes() {
    for writing in [true, false] {
        assert_eq!(keys(&LAWFUL, writing), [""; 0]);
        assert_eq!(keys(&IMPLEMENTATION, writing), [""; 0]);
        let both = Case {
            head: "Round: 1\nCause: spec\nChanged: verification.md, spec.md\nReason: r",
            spec_before: Some("Status: draft\nother\n"),
            ..LAWFUL
        };
        assert_eq!(keys(&both, writing), [""; 0]);
    }
}

// req: FR-ART-029 AC 4
#[test]
fn wants_cause_changed_reason_and_changes_to_agree() {
    let head = |cause: &str, changed: &str, reason: &str| {
        format!("Round: 1\nCause: {cause}\nChanged: {changed}\nReason: {reason}")
    };
    for text in [
        head("spec", "none", "r"),
        head("implementation", "spec.md", "r"),
        head("spec", "verification.md", "TBD"),
        head("spec", "verification.md, verification.md", "r"),
        head("spec", "plan.md", "r"),
        head("tests", "none", "r"),
        "Round: 1\nCause: spec\nReason: r".to_owned(),
    ] {
        let case = Case {
            head: &text,
            ..LAWFUL
        };
        assert!(keys(&case, false).contains(&"spec-check-invalid"), "{text}");
    }
    for changes in ["", "None", "- None", "prose"] {
        let case = Case { changes, ..LAWFUL };
        assert_eq!(keys(&case, false), ["spec-check-invalid"], "{changes}");
    }
    let changed = Case {
        changes: "- spec.md: x",
        ..IMPLEMENTATION
    };
    assert_eq!(keys(&changed, false), ["spec-check-invalid"]);
}

// req: FR-ART-029 AC 5
#[test]
fn wants_the_spec_back_in_draft_when_the_agent_finishes() {
    let case = Case {
        spec: APPROVED,
        ..LAWFUL
    };
    let found_while_writing = found(&case, true);
    assert_eq!(keys(&case, true), ["spec-check-invalid"]);
    assert!(found_while_writing[0].1.contains("spec.md"));
    assert_eq!(keys(&case, false), [""; 0]);
}

// req: FR-ART-029 AC 7
#[test]
fn wants_the_round_of_its_folder() {
    let case = Case {
        head: "Round: 2\nCause: spec\nChanged: verification.md\nReason: r",
        ..LAWFUL
    };
    assert_eq!(keys(&case, false), ["round-line-invalid"]);
}

// req: FR-ART-029 AC 9
#[test]
fn holds_changed_against_the_copies() {
    let missing = Case {
        verification_before: None,
        ..LAWFUL
    };
    assert_eq!(keys(&missing, false), ["spec-before-invalid"]);
    let no_spec_copy = Case {
        spec_before: None,
        ..LAWFUL
    };
    assert_eq!(keys(&no_spec_copy, false), ["spec-before-invalid"]);
    for case in [
        Case {
            verification_before: Some(VERIFICATION),
            ..LAWFUL
        },
        Case {
            spec_before: Some("Status: draft\nother\n"),
            ..LAWFUL
        },
        Case {
            verification_before: Some("old\n"),
            ..IMPLEMENTATION
        },
    ] {
        assert_eq!(keys(&case, true), ["spec-before-invalid"]);
        assert_eq!(keys(&case, false), [""; 0]);
    }
}

#[test]
fn reads_wrapped_items_and_wants_a_file_named() {
    for changes in [
        "- verification.md AC-2: metode diganti\n  dari command ke agent-check",
        "Yang berubah:\n\n- verification.md AC-2: metode",
    ] {
        let case = Case { changes, ..LAWFUL };
        assert_eq!(keys(&case, false), [""; 0], "{changes}");
    }
    let case = Case {
        changes: "- sudah diperbaiki",
        ..LAWFUL
    };
    assert_eq!(keys(&case, false), ["spec-check-invalid"]);
}

// req: FR-ART-029 AC 4
#[test]
fn refuses_a_changed_file_for_an_implementation_cause_once() {
    let case = Case {
        head: "Round: 1\nCause: implementation\nChanged: spec.md\nReason: the label is missing",
        ..IMPLEMENTATION
    };
    let found = found(&case, false);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].0, "spec-check-invalid");
    assert!(found[0].1.contains("Changed:"));
}

#[test]
fn ignores_the_status_line_of_the_head_alone() {
    let case = Case {
        head: "Round: 1\nCause: spec\nChanged: spec.md\nReason: r",
        spec: "Status: draft\n## Approach\nStatus: 201\n",
        spec_before: Some("Status: draft\n## Approach\nStatus: 200\n"),
        verification_before: Some(VERIFICATION),
        changes: "- spec.md Approach: x",
    };
    assert_eq!(keys(&case, true), [""; 0]);
}

#[test]
fn counts_each_item_and_none_inside_code() {
    for changes in [
        "- verification.md AC-2: metode\n- TBD",
        "```\n- verification.md AC-2: metode\n```",
    ] {
        let case = Case { changes, ..LAWFUL };
        assert_eq!(keys(&case, false), ["spec-check-invalid"], "{changes}");
    }
    let case = Case {
        changes: "- verification.md AC-2: metode\n```\n- TBD\n```",
        ..LAWFUL
    };
    assert_eq!(keys(&case, false), [""; 0]);
}
