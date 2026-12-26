//! Writes that a running agent run makes lawful, and the content rules.

use std::fs;
use std::os::unix::fs::PermissionsExt;

use crate::guard::testing::{Fixture, REVIEW_CODE};
use crate::guard::*;

const REVIEWER: Caller<'static> = Caller::Subagent("argani:reviewer");
const BUILDER: Caller<'static> = Caller::Subagent("argani:builder");
const WRITER: Caller<'static> = Caller::Subagent("argani:spec-writer");

// req: FR-HOK-003 AC 1, FR-HOK-003 AC 2
#[test]
fn allows_the_outputs_of_the_running_runs_only() {
    let fixture = Fixture::new();
    fixture.claim(
        Some("s1"),
        &[
            ("argani:reviewer", &[REVIEW_CODE]),
            ("argani:reviewer", &["review/round-1/review-ux.md"]),
        ],
    );

    assert_eq!(fixture.text(REVIEWER, REVIEW_CODE, "PASS"), "allow");
    // Two parallel runs of one agent are not told apart (R-HOK-08).
    assert_eq!(
        fixture.text(REVIEWER, "review/round-1/review-ux.md", "PASS"),
        "allow"
    );
    for path in [
        "review/round-2/review-code.md",
        "review/round-1/review-security.md",
    ] {
        assert_eq!(
            fixture.text(REVIEWER, path, "PASS"),
            "not-your-output",
            "{path}"
        );
    }
    assert_eq!(
        fixture.text(BUILDER, REVIEW_CODE, "PASS"),
        "agent-not-running"
    );
}

// req: FR-HOK-003 AC 3, FR-HOK-003 AC 4, FR-ART-029 AC 14
#[test]
fn keeps_revisions_and_finished_returns() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:builder", &["returns/spec-1.md"])]);

    assert_eq!(fixture.text(BUILDER, "returns/spec-1.md", "x"), "allow");
    assert_eq!(
        fixture.text(WRITER, "returns/spec-1.md", "x"),
        "agent-not-running"
    );
    assert_eq!(
        fixture.text(WRITER, "revisions/1/spec.md", "x"),
        "binary-only"
    );

    fixture.claim(Some("s1"), &[("argani:builder", &["returns/spec-2.md"])]);
    assert_eq!(
        fixture.text(BUILDER, "returns/spec-1.md", "x"),
        "not-your-output"
    );
}

// req: FR-HOK-003 AC 6
#[test]
fn gives_the_verifier_no_file() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:verifier", &[])]);
    let verifier = Caller::Subagent("argani:verifier");

    for path in [
        "review/round-1/acceptance.md",
        "review/round-1/evidence/ac-1.log",
    ] {
        assert_eq!(fixture.text(verifier, path, "x"), "binary-only");
    }
    assert_eq!(
        fixture.judge(verifier, "build.md", Change::Write(Some("x"))),
        Decision::deny(Rule::NotYourOutput(Vec::new()), fixture.path("build.md"))
    );
}

#[test]
fn lists_every_output_of_the_callers_runs_once() {
    let fixture = Fixture::new();
    fixture.claim(
        Some("s1"),
        &[
            ("argani:builder", &["plan.md", "build.md"]),
            ("argani:builder", &["build.md"]),
        ],
    );

    let outputs = vec![fixture.path("plan.md"), fixture.path("build.md")];
    assert_eq!(
        fixture.judge(BUILDER, "other.md", Change::Write(Some("x"))),
        Decision::deny(Rule::NotYourOutput(outputs), fixture.path("other.md"))
    );
}

// req: FR-HOK-005 AC 1, FR-HOK-005 AC 3
#[test]
fn refuses_the_agents_of_a_session_that_lost_the_claim() {
    let fixture = Fixture::new();
    fixture.claim(Some("other"), &[("argani:builder", &["build.md"])]);

    assert_eq!(fixture.text(BUILDER, "build.md", "x"), "claim-not-held");
    let outside = locate(&fixture.home, &fixture.project, "src/contact.html");
    let actor = Actor {
        session: Some("s1"),
        caller: BUILDER,
    };
    let decision = judge_write(&fixture.home, &outside, &actor, Change::Write(None));
    assert_eq!(decision, Decision::None);
}

// req: FR-HOK-005 AC 2
#[test]
fn refuses_every_writer_of_a_cancelled_task() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:builder", &["build.md"])]);
    fs::write(fixture.task.join("cancel.md"), "").unwrap();

    for caller in [BUILDER, Caller::Main] {
        assert_eq!(fixture.text(caller, "build.md", "x"), "task-cancelled");
    }
}

// req: FR-HOK-005 AC 7, FR-HOK-014 AC 2
#[test]
fn does_not_ask_whether_the_claim_has_lapsed_or_which_session_it_is_without_both() {
    let fixture = Fixture::new();
    // The claim of the fixture was last active long ago.
    fixture.claim(Some("s1"), &[("argani:builder", &["build.md"])]);
    assert_eq!(fixture.text(BUILDER, "build.md", "x"), "allow");

    fixture.claim(None, &[("argani:builder", &["build.md"])]);
    assert_eq!(fixture.text(BUILDER, "build.md", "x"), "allow");

    fixture.claim(Some("other"), &[("argani:builder", &["build.md"])]);
    let actor = Actor {
        session: None,
        caller: BUILDER,
    };
    let target = locate(&fixture.home, &fixture.project, &fixture.path("build.md"));
    let decision = judge_write(&fixture.home, &target, &actor, Change::Write(None));
    assert_eq!(decision, Decision::Allow);
}

// req: FR-HOK-005 AC 5, FR-HOK-015 AC 3
#[test]
fn refuses_without_a_claim_it_can_read() {
    let fixture = Fixture::new();
    assert_eq!(fixture.text(BUILDER, "build.md", "x"), "claim-not-held");

    let claim = fixture.home.claim_file("web", 12);
    fs::create_dir_all(claim.parent().unwrap()).unwrap();
    fs::write(&claim, "{").unwrap();
    assert_eq!(fixture.text(BUILDER, "build.md", "x"), "claim-not-held");

    fs::write(&claim, "{\"schemaVersion\":2}").unwrap();
    assert_eq!(fixture.text(BUILDER, "build.md", "x"), "claim-schema-newer");
}

// req: FR-HOK-015 AC 1
#[test]
fn answers_an_unreadable_claim_with_a_guard_error() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:builder", &["build.md"])]);
    let claim = fixture.home.claim_file("web", 12);
    fs::set_permissions(&claim, fs::Permissions::from_mode(0o000)).unwrap();

    assert_eq!(fixture.text(BUILDER, "build.md", "x"), "guard-error");
    assert!(is_bound(&fixture.home, &fixture.actor(Caller::Main)).is_err());
}

// req: FR-HOK-014 AC 1
#[test]
fn takes_every_run_together_when_agents_cannot_be_told_apart() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:builder", &["build.md"])]);

    assert_eq!(fixture.text(Caller::Unknown, "build.md", "x"), "allow");
    assert_eq!(
        fixture.text(Caller::Unknown, "plan.md", "x"),
        "not-your-output"
    );
    fixture.claim(Some("s1"), &[]);
    assert_eq!(
        fixture.text(Caller::Unknown, "build.md", "x"),
        "agent-not-running"
    );
}

// req: FR-HOK-006 AC 1
#[test]
fn wants_the_verdict_on_the_first_line() {
    let fixture = Fixture::new();
    fixture.claim(
        Some("s1"),
        &[
            ("argani:reviewer", &[REVIEW_CODE]),
            ("argani:approver", &["decision.md"]),
        ],
    );
    let approver = Caller::Subagent("argani:approver");

    for bad in ["# Review\nPASS", "\nPASS", "", "PASSED", "pass", "APPROVE"] {
        assert_eq!(
            fixture.text(REVIEWER, REVIEW_CODE, bad),
            "verdict-line",
            "{bad:?}"
        );
    }
    for good in ["PASS all good", "CHANGES", "\u{feff}PASS\r\nx"] {
        assert_eq!(
            fixture.text(REVIEWER, REVIEW_CODE, good),
            "allow",
            "{good:?}"
        );
    }
    assert_eq!(
        fixture.text(approver, "decision.md", "ESCALATE why"),
        "allow"
    );
    assert_eq!(
        fixture.text(approver, "decision.md", "PASS"),
        "verdict-line"
    );
}

// req: FR-HOK-006 AC 2
#[test]
fn lets_only_draft_replace_a_status() {
    let fixture = Fixture::new();
    fixture.claim(
        Some("s1"),
        &[("argani:spec-writer", &["spec.md", "intent.md"])],
    );
    let approved = "# Spec\nStatus: approved by argani on 2026-12-04\n\n## Approach\nA\n";
    fs::write(fixture.task.join("spec.md"), approved).unwrap();
    let edit = |old, new| {
        let change = Change::Edit {
            old: Some(old),
            new: Some(new),
            all: false,
        };
        fixture.name(fixture.judge(WRITER, "spec.md", change))
    };

    assert_eq!(edit("A\n", "B\n"), "allow");
    assert_eq!(edit("approved by argani on 2026-12-04", "draft"), "allow");
    assert_eq!(
        edit(
            "approved by argani on 2026-12-04",
            "approved by human on 2026-12-05"
        ),
        "status-changed"
    );
    assert_eq!(
        edit("Status: approved by argani on 2026-12-04\n", ""),
        "status-changed"
    );
    let fenced = "```\nStatus: approved by argani on 2026-12-04\n```\n";
    assert_eq!(fixture.text(WRITER, "spec.md", fenced), "status-changed");
    assert_eq!(
        fixture.text(WRITER, "intent.md", "Status: draft\n"),
        "allow"
    );
    assert_eq!(fixture.text(WRITER, "intent.md", "text\n"), "allow");
    assert_eq!(
        fixture.text(WRITER, "intent.md", "Status: approved\n"),
        "status-changed"
    );
}

// req: FR-HOK-006 AC 3
#[test]
fn refuses_content_it_cannot_work_out() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:approver", &["decision.md"])]);
    let approver = Caller::Subagent("argani:approver");
    let decision = fixture.task.join("decision.md");
    let edit = |old, new, all| {
        let change = Change::Edit {
            old: Some(old),
            new: Some(new),
            all,
        };
        fixture.name(fixture.judge(approver, "decision.md", change))
    };

    assert_eq!(edit("", "APPROVE", false), "allow");
    assert_eq!(edit("a", "b", false), "content-unknown");
    fs::write(&decision, "").unwrap();
    assert_eq!(edit("", "APPROVE", false), "allow");
    fs::write(&decision, "APPROVE x x\n").unwrap();
    assert_eq!(edit("missing", "b", false), "content-unknown");
    assert_eq!(edit("", "b", false), "content-unknown");
    assert_eq!(edit("x", "y", true), "allow");
    assert_eq!(edit("APPROVE", "no", false), "verdict-line");
    fs::write(&decision, [0xff]).unwrap();
    assert_eq!(edit("a", "b", false), "content-unknown");
}

// req: FR-HOK-006 AC 3
#[test]
fn refuses_a_judged_file_whose_new_content_it_does_not_get() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:approver", &["decision.md"])]);
    let approver = Caller::Subagent("argani:approver");

    for change in [
        Change::Write(None),
        Change::Edit {
            old: None,
            new: None,
            all: false,
        },
    ] {
        let decision = fixture.judge(approver, "decision.md", change);
        assert_eq!(fixture.name(decision), "content-unknown", "{change:?}");
    }
}

#[test]
fn applies_an_edit_once_or_everywhere_as_the_tool_does() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:spec-writer", &["intent.md"])]);
    fs::write(fixture.task.join("intent.md"), "# draft\n\nStatus: draft\n").unwrap();
    let edit = |all| {
        let change = Change::Edit {
            old: Some("draft"),
            new: Some("approved"),
            all,
        };
        fixture.name(fixture.judge(WRITER, "intent.md", change))
    };

    assert_eq!(edit(false), "allow");
    assert_eq!(edit(true), "status-changed");
}

#[test]
fn reads_the_file_it_judges_or_reports_a_guard_error() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:spec-writer", &["spec.md"])]);
    fs::create_dir(fixture.task.join("spec.md")).unwrap();

    assert_eq!(fixture.text(WRITER, "spec.md", "x"), "guard-error");
}

#[test]
fn binds_a_caller_through_the_claims_of_its_session() {
    let fixture = Fixture::new();
    let bound = |caller| is_bound(&fixture.home, &fixture.actor(caller)).unwrap();
    let helper = Caller::Subagent("web-helper");
    assert!(!bound(Caller::Main));

    fixture.claim(Some("s1"), &[("web-helper", &[])]);
    fs::write(fixture.home.root().join("projects/stray"), "").unwrap();
    fs::write(fixture.home.activity_file("web", 12), "{}").unwrap();

    assert!(bound(Caller::Main) && bound(Caller::Unknown) && bound(helper));
    assert!(!bound(Caller::Subagent("Explore")));
    let found = session_claims(&fixture.home, "s1").unwrap();
    assert_eq!((found.len(), found[0].number), (1, 12));
    let unknown = Actor {
        session: None,
        caller: Caller::Main,
    };
    assert!(!is_bound(&fixture.home, &unknown).unwrap());
    fixture.claim(Some("other"), &[("web-helper", &[])]);
    assert!(!bound(Caller::Main) && !bound(helper));
}

#[test]
fn refuses_when_a_file_it_judges_by_cannot_be_read() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[("argani:reviewer", &[REVIEW_CODE])]);
    let review = fixture.task.join(REVIEW_CODE);
    fs::create_dir_all(review.parent().unwrap()).unwrap();
    fs::write(&review, "PASS").unwrap();
    let edit = Change::Edit {
        old: Some("PASS"),
        new: Some("CHANGES"),
        all: false,
    };

    fs::set_permissions(&review, fs::Permissions::from_mode(0o000)).unwrap();
    let unread = fixture.judge(REVIEWER, REVIEW_CODE, edit);
    std::os::unix::fs::symlink("cancel.md", fixture.task.join("cancel.md")).unwrap();
    let cancel = fixture.judge(REVIEWER, REVIEW_CODE, Change::Write(Some("PASS")));

    assert_eq!(fixture.name(unread), "guard-error");
    assert_eq!(fixture.name(cancel), "guard-error");
}
