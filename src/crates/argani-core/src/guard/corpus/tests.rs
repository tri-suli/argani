//! NFR-HOK-004: every row of PRD-06 sections 10.4 and 10.4.2 for every actor, judged twice.
//! The rows of section 10.4.1 are beside the shell fixture. The expectations are read from the
//! tables, so that a guard that differs from them fails here.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};

use crate::guard::testing::{Fixture, REVIEW_CODE};
use crate::guard::*;

const AGENTS: [&str; 6] = [
    "argani:intake",
    "argani:spec-writer",
    "argani:builder",
    "argani:reviewer",
    "argani:verifier",
    "argani:approver",
];
/// The claim of every scenario is held by this session.
const HOLDER: &str = "s1";

fn actors() -> Vec<Actor<'static>> {
    let actor = |session, caller| Actor {
        session: Some(session),
        caller,
    };
    let mut actors: Vec<_> = AGENTS
        .iter()
        .map(|name| actor(HOLDER, Caller::Subagent(name)))
        .collect();
    actors.extend([
        actor(HOLDER, Caller::Main),
        // Another session, as its main session and as one of its agents.
        actor("s2", Caller::Main),
        actor("s2", Caller::Subagent("argani:builder")),
        // Merged mode: the reader cannot tell agents apart.
        actor(HOLDER, Caller::Unknown),
    ]);
    actors
}

#[derive(Clone, Copy)]
enum Claimed {
    /// A run of every agent with these files to write.
    Runs(&'static [&'static str]),
    NoRuns,
    Missing,
    Text(&'static str),
    HeldElsewhere,
    Unreadable,
}

fn fixture(claimed: Claimed) -> Fixture {
    let fixture = Fixture::new();
    let outputs = match claimed {
        Claimed::Runs(outputs) => outputs,
        _ => &["plan.md"],
    };
    let runs: Vec<(&str, &[&str])> = AGENTS.iter().map(|name| (*name, outputs)).collect();
    let claim = fixture.home.claim_file("web", 12);
    match claimed {
        Claimed::Missing => {}
        Claimed::NoRuns => fixture.claim(Some(HOLDER), &[]),
        Claimed::HeldElsewhere => fixture.claim(Some("s9"), &runs),
        Claimed::Text(text) => {
            fixture.claim(Some(HOLDER), &runs);
            fs::write(claim, text).unwrap();
        }
        Claimed::Unreadable => {
            fixture.claim(Some(HOLDER), &runs);
            fs::set_permissions(claim, fs::Permissions::from_mode(0o000)).unwrap();
        }
        Claimed::Runs(_) => fixture.claim(Some(HOLDER), &runs),
    }
    fixture
}

/// The decision, after checking that the same event gives it again.
fn decided(fixture: &Fixture, actor: &Actor<'_>, path: &str, change: Change<'_>) -> Decision {
    let judge = || {
        let path = fixture.task.join(path);
        let target = locate(&fixture.home, &fixture.project, path.to_str().unwrap());
        judge_write(&fixture.home, &target, actor, change)
    };
    let first = judge();
    assert_eq!(judge(), first, "{actor:?} {path}");
    first
}

fn judged(fixture: &Fixture, actor: &Actor<'_>, path: &str, change: Change<'_>) -> &'static str {
    fixture.name(decided(fixture, actor, path, change))
}

/// Rows 1, 2, and 4 to 7 hold for every actor.
fn for_all(fixture: &Fixture, path: &str, expected: &str) {
    for actor in actors() {
        let found = judged(fixture, &actor, path, Change::Write(Some("x")));
        assert_eq!(found, expected, "{actor:?} {path}");
    }
}

/// What rows 8 to 10 give an actor before the runs are looked at, when the claim file is
/// readable, of a known version, and held by `HOLDER`.
fn before_the_runs(actor: &Actor<'_>) -> Option<&'static str> {
    match actor {
        Actor {
            caller: Caller::Main,
            ..
        } => Some("no-agent-run"),
        Actor {
            session: Some(HOLDER),
            ..
        } => None,
        _ => Some("claim-not-held"),
    }
}

// req: NFR-HOK-004
#[test]
fn judges_the_rows_that_do_not_depend_on_the_actor() {
    let writable = Claimed::Runs(&["plan.md"]);
    // Row 1.
    for_all(&fixture(writable), "../../../../../web/src/app.rs", "none");
    let absent = fixture(writable);
    fs::remove_dir_all(absent.home.root()).unwrap();
    for_all(&absent, "plan.md", "none");
    // Row 2: a home that must not be written.
    for home_file in [Some("{\"schemaVersion\":2}"), Some("{"), None] {
        let limited = fixture(writable);
        let file = limited.home.root().join("home.json");
        match home_file {
            Some(text) => fs::write(file, text).unwrap(),
            None => fs::remove_file(file).unwrap(),
        }
        // Before rows 4 and 5: no event, which could not be written there.
        for path in ["plan.md", "../../project.json", "notes/a.md"] {
            for actor in actors() {
                let decision = decided(&limited, &actor, path, Change::Write(Some("x")));
                assert!(
                    matches!(&decision, Decision::Deny(denial)
                        if denial.rule == Rule::BinaryOnly && !denial.logged),
                    "{actor:?} {path} {decision:?}"
                );
            }
        }
    }
    // Row 4.
    let outside_tasks = [
        "../../claims/12.json",
        "../../project.json",
        "../../../../home.json",
        "../../.hidden/x",
        "../.hidden/spec.md",
    ];
    for path in outside_tasks {
        for_all(&fixture(writable), path, "binary-only");
    }
    // Rows 5 to 7, each with the claim that would allow it.
    for_all(
        &fixture(Claimed::Runs(&["notes/a.md"])),
        "notes/a.md",
        "human-notes",
    );
    for path in [
        "task.json",
        "history.jsonl",
        "ratings.jsonl",
        "needs-human.md",
        "review/round-1/acceptance.md",
        ".tmp-1-ab",
    ] {
        for_all(&fixture(writable), path, "binary-only");
    }
    let cancelled = fixture(writable);
    fs::write(cancelled.task.join("cancel.md"), "x").unwrap();
    for_all(&cancelled, "plan.md", "task-cancelled");
    for_all(&cancelled, "notes/a.md", "human-notes");
}

// req: NFR-HOK-004
#[test]
fn judges_the_rows_of_the_claim_and_its_runs_for_every_actor() {
    let plan: &'static [&'static str] = &["plan.md"];
    // Rows 3, 9, and 10: the main session stops at row 8 before the claim is read.
    for (claimed, expected) in [
        (Claimed::Unreadable, "guard-error"),
        (Claimed::Text("{\"schemaVersion\":2}"), "claim-schema-newer"),
        (Claimed::Missing, "claim-not-held"),
        (Claimed::Text("{"), "claim-not-held"),
        (Claimed::HeldElsewhere, "claim-not-held"),
    ] {
        let fixture = fixture(claimed);
        for actor in actors() {
            let expected = match actor.caller {
                Caller::Main => "no-agent-run",
                _ => expected,
            };
            let found = judged(&fixture, &actor, "plan.md", Change::Write(Some("x")));
            assert_eq!(found, expected, "{actor:?}");
        }
    }
    // Rows 8, 11, 12, and 14.
    for (claimed, path, expected) in [
        (Claimed::NoRuns, "plan.md", "agent-not-running"),
        (Claimed::Runs(plan), "build.md", "not-your-output"),
        (Claimed::Runs(plan), "plan.md", "allow"),
    ] {
        let fixture = fixture(claimed);
        for actor in actors() {
            let expected = before_the_runs(&actor).unwrap_or(expected);
            let found = judged(&fixture, &actor, path, Change::Write(Some("x")));
            assert_eq!(found, expected, "{actor:?} {path}");
        }
    }
    // Row 12 looks at the runs of the agent itself, not at those of the others.
    let shared = Fixture::new();
    let build: &[&str] = &["build.md"];
    let runs = [("argani:builder", build), ("argani:verifier", plan)];
    shared.claim(Some(HOLDER), &runs);
    for (agent, path, expected) in [
        ("argani:builder", "build.md", "allow"),
        ("argani:builder", "plan.md", "not-your-output"),
        ("argani:verifier", "build.md", "not-your-output"),
        ("argani:verifier", "plan.md", "allow"),
    ] {
        let actor = Actor {
            session: Some(HOLDER),
            caller: Caller::Subagent(agent),
        };
        let found = judged(&shared, &actor, path, Change::Write(Some("x")));
        assert_eq!(found, expected, "{agent} {path}");
    }
    // Row 11 names the agent; in merged mode the runs of every agent count.
    let other = Fixture::new();
    other.claim(Some(HOLDER), &[("general-purpose", plan)]);
    for actor in actors() {
        let merged = match actor.caller {
            Caller::Unknown => "allow",
            _ => "agent-not-running",
        };
        let expected = before_the_runs(&actor).unwrap_or(merged);
        let found = judged(&other, &actor, "plan.md", Change::Write(Some("x")));
        assert_eq!(found, expected, "{actor:?}");
    }
}

// req: NFR-HOK-004
#[test]
fn judges_the_content_rows_for_every_actor() {
    let outputs: &'static [&'static str] = &[REVIEW_CODE, "decision.md", "spec.md"];
    let unknown = Change::Edit {
        old: Some("absent"),
        new: Some("y"),
        all: false,
    };
    let fixture = fixture(Claimed::Runs(outputs));
    fs::write(fixture.task.join("spec.md"), "Status: draft\n").unwrap();
    for (path, change, expected) in [
        (REVIEW_CODE, Change::Write(Some("# Review")), "verdict-line"),
        (REVIEW_CODE, Change::Write(Some("PASS")), "allow"),
        ("decision.md", Change::Write(Some("PASS")), "verdict-line"),
        ("decision.md", Change::Write(Some("ESCALATE")), "allow"),
        (
            "spec.md",
            Change::Write(Some("Status: approved\n")),
            "status-changed",
        ),
        ("spec.md", Change::Write(Some("Status: draft\n")), "allow"),
        ("spec.md", unknown, "content-unknown"),
    ] {
        for actor in actors() {
            let expected = before_the_runs(&actor).unwrap_or(expected);
            let found = judged(&fixture, &actor, path, change);
            assert_eq!(found, expected, "{actor:?} {path}");
        }
    }
}

/// Section 10.4.2 has no actor: `judge_read` takes none.
// req: NFR-HOK-004
#[test]
fn judges_every_row_of_a_read() {
    let judged = |fixture: &Fixture, path: &str| {
        let judge = || judge_read(&fixture.home, &fixture.project, path);
        let first = judge();
        assert_eq!(judge(), first, "{path}");
        fixture.name(first)
    };
    let fixture = Fixture::new();
    let spec = fixture.path("spec.md");
    let turn = fixture.project.join("turn");
    symlink(&turn, &turn).unwrap();
    // Row 2.
    assert_eq!(judged(&fixture, &spec), "allow");
    // Rows 1 and 3.
    assert_eq!(judged(&fixture, "turn/spec.md"), "none");
    assert_eq!(judged(&fixture, "src/app.rs"), "none");
    let claim = fixture.home.claim_file("web", 12);
    assert_eq!(judged(&fixture, claim.to_str().unwrap()), "none");
    for home_file in [Some("{\"schemaVersion\":2}"), Some("{"), None] {
        let limited = Fixture::new();
        let file = limited.home.root().join("home.json");
        match home_file {
            Some(text) => fs::write(file, text).unwrap(),
            None => fs::remove_file(file).unwrap(),
        }
        assert_eq!(judged(&limited, &limited.path("spec.md")), "none");
    }
    fs::remove_dir_all(fixture.home.root()).unwrap();
    assert_eq!(judged(&fixture, &spec), "none");
}
