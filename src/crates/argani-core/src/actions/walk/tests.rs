//! The paths of FR-ART-018 AC 5 and 6, one step after another on the files of a task: what an
//! Agent or the binary would write next is put there as a fixture.

use std::fs;

use super::super::direction::{Target, Via};
use super::super::testing::{Fixture, environment, fixture};
use super::super::{Answer, QuestionReply, Reply};
use crate::stage::tests::*;

/// Who changes the next file of a task at each stage; a finished task has no next file.
const MOVERS: [(&str, &str); 13] = [
    ("needs-intake", "Agent intake"),
    ("needs-intent-approval", "binary approve"),
    ("needs-spec", "Agent spec-writer"),
    ("needs-spec-approval", "binary approve"),
    ("needs-spec-check", "Agent spec-writer"),
    ("needs-build", "Agent builder"),
    ("needs-rework", "Agent builder"),
    ("needs-review", "Agent reviewer and verifier"),
    ("needs-decision", "Agent approver"),
    ("needs-handover", "Agent publisher or binary"),
    ("needs-human", "open entry"),
    ("done", ""),
    ("cancelled", ""),
];

/// Synced twice: the stage is `expected`, something moves the task on, the second sync writes
/// nothing, and deriving writes nothing, with or without the working directory.
#[track_caller]
fn at(task: &Fixture, expected: &str) {
    // A finished task refuses the action; either way the second call changes nothing.
    let first = task.actions().sync(&task.task, None);
    let finished = matches!(expected, "done" | "cancelled");
    assert!(finished || first.is_ok(), "{expected}: {first:?}");
    let written = task.tree();
    let _ = task.actions().sync(&task.task, None);
    assert_eq!(task.tree(), written, "{expected}");

    let stage = task.stage();
    assert_eq!(stage.name(), expected, "{stage:?}");
    assert!(
        MOVERS.iter().any(|(name, _)| *name == expected),
        "{expected}"
    );
    if expected == "needs-human" {
        let entries = task.read("needs-human.md");
        let last = entries.rsplit("## Visit ").next().unwrap();
        assert!(!last.contains("\nAnswered:"), "{entries}");
    }
    let directory = task.home.project("web").unwrap().paths[0].clone();
    fs::remove_dir_all(&directory).unwrap();
    assert_eq!(task.stage(), stage, "{expected}");
    fs::create_dir(&directory).unwrap();
    assert_eq!(task.tree(), written, "{expected}");
}

/// Writes every file of `folder` but the request.
fn add(task: &Fixture, folder: Folder) {
    for (name, content) in &folder.0.files {
        if name != "request.md" {
            super::super::testing::write(&task.task.folder.join(name), content.as_deref().unwrap());
        }
    }
}

fn answer(task: &Fixture, reply: Reply) {
    let answer = Answer {
        visit: None,
        reply,
        via: Via::Cli,
    };
    task.actions()
        .answer(&task.task, &answer, &environment())
        .unwrap();
}

fn text() -> Reply {
    Reply::Questions(vec![(1, QuestionReply::Text("yes".to_owned()))])
}

fn note() -> Reply {
    Reply::Note("Fix the form.".to_owned())
}

fn result(passed: bool) -> Reply {
    Reply::Results {
        results: vec![(2, passed)],
        note: None,
    }
}

fn approve(task: &Fixture, target: Target) {
    task.actions()
        .approve(&task.task, target, None, &environment())
        .unwrap();
}

fn rework(task: &Fixture) {
    task.actions().rework(&task.task, "Fix the form.").unwrap();
}

fn files() -> Folder {
    Folder::new()
}

// req: FR-ART-018 AC 5
#[test]
fn path_of_a_normal_task_and_of_its_questions() {
    let task = fixture(Folder::new());
    at(&task, "needs-intake");
    let asking = intent_with("draft", "", QUESTION);
    add(&task, files().with("intent.md", asking));
    at(&task, "needs-human");
    answer(&task, text());
    at(&task, "needs-intake");
    add(&task, files().with("intent.md", intent("draft")));
    at(&task, "needs-intent-approval");
    approve(&task, Target::Intent);
    at(&task, "needs-spec");
    let asking = spec_with("draft", "", SECOND_QUESTION);
    let checks = |spec: String| {
        files()
            .with("spec.md", spec)
            .with("verification.md", verification())
    };
    add(&task, checks(asking));
    at(&task, "needs-human");
    answer(&task, text());
    at(&task, "needs-spec");
    add(&task, checks(spec("draft")));
    at(&task, "needs-spec-approval");
    approve(&task, Target::Spec);
    at(&task, "needs-build");
    let plan = Folder::built(&[]).text("plan.md");
    let asking = build_with(QUESTION, &[]);
    add(
        &task,
        files().with("plan.md", plan).with("build.md", asking),
    );
    at(&task, "needs-human");
    answer(&task, text());
    at(&task, "needs-build");
    add(&task, files().with("build.md", build(&[])));
    at(&task, "needs-review");
    add(&task, files().reviewed(1, "PASS", "PASS"));
    at(&task, "needs-decision");
    add(&task, files().with("decision.md", decision("APPROVE", 1)));
    at(&task, "needs-handover");
    add(&task, files().with("handover.md", handover(1)));
    at(&task, "done");
}

/// Round 1 with a finding, its spec check, and its rework.
fn reworked_round_1() -> Fixture {
    let task = fixture(Folder::built(&[]));
    at(&task, "needs-review");
    add(&task, files().reviewed(1, "CHANGES", "PASS"));
    at(&task, "needs-spec-check");
    add(
        &task,
        files().with("review/round-1/spec-check.md", spec_check(1)),
    );
    at(&task, "needs-rework");
    add(&task, files().with("build.md", build(&[1])));
    at(&task, "needs-review");
    task
}

// req: FR-ART-018 AC 5
#[test]
fn path_of_the_automatic_rework() {
    let clean = reworked_round_1();
    add(&clean, files().reviewed(2, "PASS", "PASS"));
    at(&clean, "needs-decision");

    let again = reworked_round_1();
    add(&again, files().reviewed(2, "CHANGES", "PASS"));
    at(&again, "needs-human");
    answer(&again, note());
    at(&again, "needs-spec-check");
}

// req: FR-ART-018 AC 5
#[test]
fn path_of_the_rework_of_the_human() {
    let task = fixture(Folder::clean());
    at(&task, "needs-decision");
    rework(&task);
    at(&task, "needs-spec-check");
    // A second one before the first is handled.
    rework(&task);
    at(&task, "needs-spec-check");
    add(
        &task,
        files().with("review/round-3/spec-check.md", spec_check(3)),
    );
    at(&task, "needs-rework");
    add(&task, files().with("build.md", build(&[3])));
    at(&task, "needs-review");
    add(&task, files().reviewed(3, "PASS", "PASS"));
    at(&task, "needs-decision");
}

/// The result of the action of the human, as the writer of `acceptance.md` adds it.
fn accepted(task: &Fixture, round: u32, visit: u32, result: &str) {
    let name = format!("review/round-{round}/acceptance.md");
    let content = human_acceptance(round, Some((visit, result, "")));
    add(task, files().with(&name, content));
}

// req: FR-ART-018 AC 5
#[test]
fn path_of_an_action_of_the_human() {
    for (first, second) in [(true, true), (false, true), (false, false)] {
        let task = fixture(human_round());
        at(&task, "needs-human");
        answer(&task, result(first));
        at(&task, "needs-review");
        accepted(&task, 1, 1, if first { "PASS" } else { "FAIL" });
        if first {
            at(&task, "needs-decision");
            continue;
        }
        at(&task, "needs-spec-check");
        add(
            &task,
            files().with("review/round-1/spec-check.md", spec_check(1)),
        );
        at(&task, "needs-rework");
        add(&task, files().with("build.md", build(&[1])));
        at(&task, "needs-review");
        let round = files()
            .reviewed(2, "PASS", "PASS")
            .with("review/round-2/acceptance.md", human_acceptance(2, None))
            .without("review/round-2/evidence/ac-2-halaman-kontak.png");
        add(&task, round);
        at(&task, "needs-human");
        answer(&task, result(second));
        at(&task, "needs-review");
        accepted(&task, 2, 2, if second { "PASS" } else { "FAIL" });
        at(
            &task,
            if second {
                "needs-decision"
            } else {
                "needs-human"
            },
        );
    }
}

/// Approved in round 1, and then a change outside the task opened round 2.
fn drifted() -> Fixture {
    let task = fixture(Folder::clean().with("decision.md", decision("APPROVE", 1)));
    at(&task, "needs-handover");
    add(&task, files().opened(2).drifted(2));
    at(&task, "needs-review");
    task
}

// req: FR-ART-018 AC 5
#[test]
fn path_of_a_change_outside_the_task() {
    for (verdict, second) in [("CHANGES", "PASS"), ("PASS", "FAIL")] {
        let task = drifted();
        add(&task, files().reviewed(2, verdict, second));
        at(&task, "needs-human");
    }

    let twice = drifted();
    add(&twice, files().reviewed(2, "PASS", "PASS"));
    at(&twice, "needs-decision");
    add(&twice, files().with("decision.md", decision("APPROVE", 2)));
    at(&twice, "needs-handover");
    add(&twice, files().opened(3).drifted(3));
    at(&twice, "needs-human");
    answer(&twice, note());
    at(&twice, "needs-review");
    add(&twice, files().reviewed(3, "CHANGES", "PASS"));
    at(&twice, "needs-human");
}

// req: FR-ART-018 AC 5
#[test]
fn path_of_an_answered_escalation() {
    let task = fixture(Folder::clean().with("decision.md", decision("ESCALATE", 1)));
    at(&task, "needs-human");
    answer(&task, text());
    at(&task, "needs-decision");
    add(&task, files().with("decision.md", decision("APPROVE", 1)));
    at(&task, "needs-handover");
}

/// One task of each stage that is not finished, and whether it has a spec.
fn every_stage() -> [(Folder, &'static str, bool); 10] {
    let checked = Folder::built(&[]).reviewed(1, "CHANGES", "PASS");
    [
        (
            files().with("intent.md", intent("draft")),
            "needs-intent-approval",
            false,
        ),
        (
            Folder::spec_approved().with("spec.md", spec("draft")),
            "needs-spec-approval",
            true,
        ),
        (Folder::intent_approved(), "needs-spec", false),
        (Folder::spec_approved(), "needs-build", true),
        (
            Folder::clean().with("decision.md", decision("APPROVE", 1)),
            "needs-handover",
            true,
        ),
        (Folder::built(&[]), "needs-review", true),
        (checked.clone(), "needs-spec-check", true),
        (checked.checked(1), "needs-rework", true),
        (Folder::clean(), "needs-decision", true),
        (Folder::second_round("CHANGES", "PASS"), "needs-human", true),
    ]
}

// req: FR-ART-018 AC 5
#[test]
fn path_of_a_revision_at_every_stage() {
    for (folder, stage, has_spec) in every_stage() {
        let targets = [
            (Target::Intent, "needs-intake"),
            (Target::Spec, "needs-spec"),
        ];
        for (target, after) in targets.into_iter().take(1 + usize::from(has_spec)) {
            let task = fixture(folder.clone());
            at(&task, stage);
            task.actions()
                .revise(&task.task, target, "lebih singkat", Via::Cli)
                .unwrap();
            at(&task, after);
        }
    }
}

// req: FR-ART-018 AC 5
#[test]
fn path_of_a_cancellation_at_every_stage() {
    let stages = every_stage().map(|(folder, stage, _)| (folder, stage));
    for (folder, stage) in stages.into_iter().chain([(files(), "needs-intake")]) {
        let task = fixture(folder.clone());
        at(&task, stage);
        task.actions().cancel(&task.task, None, Via::Cli).unwrap();
        at(&task, "cancelled");
        if stage == "needs-human" {
            let task = fixture(folder);
            at(&task, stage);
            answer(&task, Reply::Cancel);
            at(&task, "cancelled");
        }
    }
}

/// Every fixture of the stage tests, read back from a disk, and every path, without a `PATH` and
/// from a working directory that is deleted.
// req: FR-ART-018 AC 6
#[cfg(unix)]
#[test]
fn derives_the_same_from_unchanged_folders_without_a_path() {
    let gone = tempfile::tempdir().unwrap().keep();
    let output = std::process::Command::new("/bin/sh")
        .args(["-c", r#"/bin/rmdir "$PWD" && exec "$0" "$@""#])
        .arg(std::env::current_exe().unwrap())
        .args(["stage::", "actions::walk::tests::path_"])
        .current_dir(&gone)
        .env("PATH", "")
        .env(ON_DISK, "1")
        .output()
        .unwrap();
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(!gone.exists());
    assert!(output.status.success(), "{report}");
    assert!(!report.contains("running 0 tests"), "{report}");
}
