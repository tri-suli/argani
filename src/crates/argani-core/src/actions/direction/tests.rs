use std::fs;

use argani_platform::lock::Lock;

use super::super::testing::{Fixture, finishes_in_child, fixture, in_child, refusal, write};
use super::*;
use crate::actions::{Error, Refusal};
use crate::home::Event;
use crate::home::testing::holder;
use crate::ledger::TaskSummary;
use crate::snapshot::{self, Marker, Status};
use crate::stage::tests::{ANSWERED, Folder, decision, handover, returned, review, visit as entry};
use crate::stage::{Column, Finding, TaskProblem, Waiting};

const RETURN: &str = "# Spec return: a\n\nReturn: 1\n\n## Problems\n\
    - spec.md AC-1 - Problem: vague Why: cannot plan\n\n=== END OF RETURN ===\n";

fn closed(cancelled: bool) -> Refusal {
    Refusal::TaskClosed {
        task: found_code(),
        cancelled,
    }
}

fn found_code() -> crate::home::TaskCode {
    crate::home::TaskCode::parse("WEB-1").unwrap()
}

fn not_allowed(column: Column) -> Refusal {
    Refusal::NotAllowed {
        task: found_code(),
        column,
    }
}

fn marker(task: &str) -> Marker {
    Marker {
        schema_version: snapshot::SCHEMA_VERSION,
        task: task.to_owned(),
        work_tree: "/work".into(),
        revision: 0,
        status: Status::Ready,
        work_dir: None,
        created_at: "2026-12-05T10:00:00.000Z".to_owned(),
        size_bytes: None,
        other: serde_json::Map::new(),
    }
}

fn snapshot_of(fixture: &Fixture, task: &str) -> std::path::PathBuf {
    let project = fixture.home.project_folder("web");
    fs::create_dir_all(snapshot::snapshot_folder(&project)).unwrap();
    marker(task).write(&project).unwrap();
    project
}

// req: FR-ART-020 AC 1
#[test]
fn cancels_a_task_in_build_and_leaves_its_artifacts() {
    let fixture = fixture(Folder::spec_approved());
    let project = snapshot_of(&fixture, "WEB-1");
    let before = fixture.artifacts();
    let actions = fixture.actions();
    let stage = actions
        .cancel(&fixture.task, Some(" wrong\ndirection "), Via::Cli)
        .unwrap();
    assert_eq!(stage, Stage::Cancelled);
    assert_eq!(
        fixture.read("cancel.md"),
        "# Cancelled: Add a contact page\n\nCancelled: 2026-12-05T10:00:00Z\n\
         Via: cli\nReason: wrong direction\n"
    );
    let mut after = fixture.artifacts();
    after.remove(&fixture.task.folder.join("cancel.md"));
    assert_eq!(after, before);
    let last = fixture.history().entries.pop().unwrap();
    assert!(matches!(last.event, Event::Stage { stage, .. } if stage == "cancelled"));
    // The snapshot is gone, and what was set aside goes after the output.
    actions.after_output().unwrap();
    assert_eq!(Marker::read(&project).unwrap(), None);
    let left = fs::read_dir(&project).unwrap().flatten();
    assert!(left.into_iter().all(|entry| {
        !entry.file_name().to_string_lossy().contains("trash") && entry.file_name() != "snapshot"
    }));
}

#[test]
fn gives_no_reason_for_a_task_that_is_not_cancelled() {
    let fixture = fixture(Folder::spec_approved());
    assert_eq!(super::cancel_reason(&fixture.task), None);
}

#[test]
fn keeps_the_snapshot_of_another_task() {
    let fixture = fixture(Folder::new());
    let project = snapshot_of(&fixture, "WEB-2");
    fixture
        .actions()
        .cancel(&fixture.task, None, Via::Office)
        .unwrap();
    assert!(fixture.read("cancel.md").ends_with("Via: office\n"));
    assert!(Marker::read(&project).unwrap().is_some());
}

#[test]
fn refuses_to_change_a_cancelled_task() {
    let fixture = fixture(Folder::spec_approved());
    let actions = fixture.actions();
    let task = &fixture.task;
    actions.cancel(task, None, Via::Cli).unwrap();
    let before = fixture.tree();
    assert_eq!(refusal(actions.cancel(task, None, Via::Cli)), closed(true));
    assert_eq!(refusal(actions.rework(task, "again")), closed(true));
    assert_eq!(
        refusal(actions.revise(task, Target::Spec, "again", Via::Cli)),
        closed(true)
    );
    assert_eq!(fixture.tree(), before);
}

// req: FR-ART-020 AC 5
#[test]
fn cancels_a_task_in_stage_error() {
    let missing = fixture(Folder::spec_approved().without("request.md"));
    let stage = missing
        .actions()
        .cancel(&missing.task, None, Via::Cli)
        .unwrap();
    assert_eq!(stage, Stage::Cancelled);

    let broken = Folder::spec_approved().with("review/round-1/checklists.md", "nonsense\n");
    let broken = fixture(broken);
    let stage = broken
        .actions()
        .cancel(&broken.task, None, Via::Cli)
        .unwrap();
    assert!(matches!(stage, Stage::Error(_)));
    assert!(broken.has("cancel.md"));
}

#[test]
fn writes_nothing_while_the_task_or_project_is_locked() {
    let fixture = fixture(Folder::new());
    let other = crate::home::testing::locks(&fixture.home);
    let project = Lock::Project {
        project: "web".to_owned(),
    };
    let held = other.acquire(&project, &holder()).unwrap();
    let locks = crate::home::testing::locks(&fixture.home)
        .with_wait_limit(std::time::Duration::from_millis(1));
    let mut actions = fixture.actions();
    actions.locks = &locks;
    let result = actions.cancel(&fixture.task, None, Via::Cli);
    assert!(matches!(
        result,
        Err(Error::Home(crate::home::Error::Lock(_)))
    ));
    assert!(!fixture.has("cancel.md"));
    drop(held);
}

#[test]
fn does_not_write_through_a_link() {
    let fixture = fixture(Folder::new());
    let outside = fixture.home.root().join("outside");
    std::os::unix::fs::symlink(&outside, fixture.task.folder.join("cancel.md")).unwrap();
    let result = fixture.actions().cancel(&fixture.task, None, Via::Cli);
    assert!(matches!(
        result,
        Err(Error::Home(crate::home::Error::Io { .. }))
    ));
    assert!(!outside.exists());
}

/// Ronde 1 is complete, round 2 runs.
fn in_second_review() -> Folder {
    Folder::built(&[1])
        .reviewed(1, "CHANGES", "PASS")
        .checked(1)
        .opened(2)
}

// req: FR-ART-022 AC 1
#[test]
fn records_the_note_as_a_new_human_round() {
    let fixture = fixture(in_second_review());
    let stage = fixture
        .actions()
        .rework(&fixture.task, "Disable the button\nwhile loading")
        .unwrap();
    assert_eq!(
        fixture.read("review/round-3/review-human.md"),
        "CHANGES\n\n- [Important] What: Disable the button while loading\n\n\
         === END OF REVIEW ===\n"
    );
    assert_eq!(stage.name(), "needs-spec-check");
    assert_eq!(stage.column(), Column::Build);
}

// req: FR-ART-022 AC 3
#[test]
fn refuses_to_rework_before_a_round_is_complete() {
    for folder in [Folder::spec_approved(), Folder::built(&[]).opened(1)] {
        let fixture = fixture(folder);
        let before = fixture.tree();
        assert_eq!(
            refusal(fixture.actions().rework(&fixture.task, "again")),
            Refusal::ReworkNoReview { task: found_code() }
        );
        assert_eq!(fixture.tree(), before);
    }
}

#[test]
fn accepts_a_second_note_before_the_first_is_handled() {
    let fixture = fixture(in_second_review());
    let actions = fixture.actions();
    actions.rework(&fixture.task, "note A").unwrap();
    let stage = actions.rework(&fixture.task, "note B").unwrap();
    assert!(
        fixture
            .read("review/round-4/review-human.md")
            .contains("note B")
    );
    let Stage::NeedsSpecCheck { round, outstanding } = stage else {
        panic!("{stage:?}");
    };
    assert_eq!(round, 4);
    assert!(outstanding.contains(&crate::stage::Finding::HumanNote { round: 3 }));
}

#[test]
fn refuses_empty_notes() {
    let fixture = fixture(Folder::intent_approved());
    let actions = fixture.actions();
    assert_eq!(
        refusal(actions.rework(&fixture.task, " \n ")),
        Refusal::NoteMissing
    );
    assert_eq!(
        refusal(actions.revise(&fixture.task, Target::Intent, "  ", Via::Cli)),
        Refusal::NoteMissing
    );
}

// req: FR-ART-021 AC 1
#[test]
fn archives_the_spec_and_keeps_the_intent() {
    // An approval that is not handed over yet: left behind, it would be read as one of the new round 1.
    let fixture = fixture(Folder::clean().with("decision.md", decision("APPROVE", 1)));
    let spec = fixture.read("spec.md");
    let stage = fixture
        .actions()
        .revise(&fixture.task, Target::Spec, "Use one column", Via::Cli)
        .unwrap();
    assert_eq!(stage.stage, Stage::NeedsSpec);
    assert_eq!(fixture.read("revisions/1/spec.md"), spec);
    assert_eq!(
        fixture.read("revisions/1/revise-note.md"),
        "# Revision 1: Add a contact page\n\nTarget: spec\nDate: 2026-12-05T10:00:00Z\n\
         Via: cli\n~~~text\nUse one column\n~~~\n"
    );
    assert!(fixture.has("intent.md"));
    for moved in [
        "spec.md",
        "verification.md",
        "plan.md",
        "build.md",
        "review",
        "decision.md",
    ] {
        assert!(!fixture.has(moved), "{moved}");
        assert!(fixture.has(&format!("revisions/1/{moved}")), "{moved}");
    }
}

fn visit(answered: &str) -> String {
    format!(
        "# Needs human: a\n\n## Visit 1\nAsked: now\nReason: agent-question\n\
         Stage: needs-rework\nRound: 1\nSource: build.md\nQuestion: a?\nContext: b.\n{answered}"
    )
}

#[test]
fn marks_the_open_entry_of_the_archive_as_superseded() {
    let fixture = fixture(Folder::spec_approved().with("needs-human.md", visit("")));
    fixture
        .actions()
        .revise(&fixture.task, Target::Spec, "note", Via::Cli)
        .unwrap();
    assert!(!fixture.has("needs-human.md"));
    assert!(
        fixture
            .read("revisions/1/needs-human.md")
            .ends_with("Context: b.\nSuperseded: revision 1\n")
    );
}

// req: FR-ART-021 AC 6
#[test]
fn moves_the_returns_of_the_gates_of_the_target() {
    for (target, kept, stage) in [
        (Target::Spec, true, "needs-spec"),
        (Target::Intent, false, "needs-intake"),
    ] {
        let folder = Folder::spec_approved()
            .with("returns/intent-1.md", RETURN)
            .with("returns/spec-1.md", RETURN)
            .with("returns/spec-2.md", RETURN);
        let fixture = fixture(folder);
        let after = fixture
            .actions()
            .revise(&fixture.task, target, "note", Via::Cli)
            .unwrap();
        assert_eq!(after.stage.name(), stage);
        assert_eq!(fixture.has("returns/intent-1.md"), kept);
        assert_eq!(fixture.has("revisions/1/returns/intent-1.md"), !kept);
        assert!(fixture.has("revisions/1/returns/spec-1.md"));
        assert!(fixture.has("revisions/1/returns/spec-2.md"));
        assert_eq!(fixture.has("intent.md"), kept);
    }
}

// req: FR-ART-021 AC 7
#[test]
fn refuses_a_target_without_document_and_uses_an_empty_revision_folder() {
    // The third return of the intent, already answered by the human (N-6).
    let answered = visit_of("returns-used-up")
        .replace("Stage: needs-build", "Stage: needs-intent-fix")
        .replace("Source: argani", "Source: returns/intent-3.md")
        + "Answer: text\n~~~text\nyes\n~~~\nAnswered: 2026-12-03T11:00:00Z\nVia: cli\n";
    let folder = Folder::intent_approved()
        .with("returns/intent-1.md", returned("intent", 1))
        .with("returns/intent-2.md", returned("intent", 2))
        .with("returns/intent-3.md", returned("intent", 3))
        .with("needs-human.md", answered);
    let fixture = fixture(folder);
    assert_eq!(fixture.stage().name(), "needs-intent-fix");
    let (before, stage) = (fixture.tree(), fixture.stage());
    assert_eq!(
        refusal(
            fixture
                .actions()
                .revise(&fixture.task, Target::Spec, "note", Via::Cli)
        ),
        not_allowed(stage.column())
    );
    assert_eq!((fixture.tree(), fixture.stage()), (before, stage.clone()));

    fs::create_dir_all(fixture.task.folder.join("revisions/1")).unwrap();
    assert_eq!(fixture.stage(), stage);
    fixture
        .actions()
        .revise(&fixture.task, Target::Intent, "note", Via::Cli)
        .unwrap();
    assert!(fixture.has("revisions/1/intent.md"));
}

#[test]
fn numbers_each_revision_after_the_one_before() {
    let folder = Folder::spec_approved()
        .with("revisions/1/revise-note.md", "old\n")
        .with("revisions/stray", "x\n");
    let fixture = fixture(folder);
    fixture
        .actions()
        .revise(&fixture.task, Target::Spec, "note", Via::Cli)
        .unwrap();
    assert!(fixture.has("revisions/2/spec.md"));
}

// req: FR-ART-021 AC 5
#[test]
fn finishes_a_stopped_revision_for_the_target_that_it_had() {
    for given in [Target::Intent, Target::Spec] {
        let fixture = fixture(Folder::spec_approved());
        fs::create_dir_all(fixture.task.folder.join("revisions/1")).unwrap();
        fs::rename(
            fixture.task.folder.join("spec.md"),
            fixture.task.folder.join("revisions/1/spec.md"),
        )
        .unwrap();
        let stage = fixture
            .actions()
            .revise(&fixture.task, given, "note of this call", Via::Cli)
            .unwrap();
        assert_eq!(stage.stage, Stage::NeedsSpec);
        assert!(fixture.has("intent.md"));
        assert!(
            fixture
                .read("revisions/1/revise-note.md")
                .contains("note of this call")
        );
    }
    // Stopped for the intent: its document is what moved first.
    let fixture = fixture(Folder::spec_approved());
    fs::create_dir_all(fixture.task.folder.join("revisions/1")).unwrap();
    fs::rename(
        fixture.task.folder.join("intent.md"),
        fixture.task.folder.join("revisions/1/intent.md"),
    )
    .unwrap();
    let stage = fixture
        .actions()
        .revise(&fixture.task, Target::Spec, "note", Via::Cli)
        .unwrap();
    assert_eq!(stage.stage, Stage::NeedsIntake);
}

/// In a child of the test below: runs the revision that the crash interface stops.
#[test]
fn revises_in_a_child_process() {
    in_child(|actions, task| {
        actions
            .revise(task, Target::Spec, "note", Via::Cli)
            .unwrap();
    });
}

// req: FR-ART-021 AC 3
#[test]
fn finishes_a_revision_stopped_after_any_file_operation() {
    let mut stopped = 0;
    for operation in 1.. {
        let folder = Folder::built(&[])
            .reviewed(1, "PASS", "PASS")
            .with("returns/spec-1.md", RETURN)
            .with("needs-human.md", visit(""));
        let fixture = fixture(folder);
        let child = "actions::direction::tests::revises_in_a_child_process";
        if finishes_in_child(&fixture, child, operation) {
            break;
        }
        stopped += 1;
        let note = fixture.has("revisions/1/revise-note.md");
        let moved = fixture.has("revisions/1/spec.md");
        if moved && !note {
            assert!(matches!(
                fixture.stage(),
                Stage::Error(TaskProblem::RevisionStopped { number: 1 })
            ));
        }
        if !note {
            fixture
                .actions()
                .revise(&fixture.task, Target::Spec, "note", Via::Cli)
                .unwrap();
        }
        assert_eq!(fixture.stage(), Stage::NeedsSpec, "after {operation}");
        for name in ["spec.md", "review", "needs-human.md", "returns/spec-1.md"] {
            assert!(!fixture.has(name), "after {operation}: {name}");
            assert!(fixture.has(&format!("revisions/1/{name}")), "{operation}");
        }
        let archive = fixture.read("revisions/1/needs-human.md");
        assert_eq!(archive.matches("Superseded: revision 1\n").count(), 1);
    }
    assert!(stopped > 8, "{stopped}");
}

#[test]
fn keeps_a_finished_task_closed_when_its_stage_is_an_error() {
    let broken = |folder: Folder| folder.with("review/round-1/checklists.md", "bad\n");
    let done = Folder::built(&[])
        .reviewed(1, "PASS", "PASS")
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1));
    for (folder, cancelled) in [
        (
            broken(Folder::spec_approved().with("cancel.md", "x\n")),
            true,
        ),
        (broken(done), false),
    ] {
        let fixture = fixture(folder);
        assert!(matches!(fixture.stage(), Stage::Error(_)));
        let before = fixture.tree();
        let actions = fixture.actions();
        for refused in [
            refusal(actions.cancel(&fixture.task, None, Via::Cli)),
            refusal(actions.rework(&fixture.task, "note")),
            refusal(actions.revise(&fixture.task, Target::Spec, "note", Via::Cli)),
            refusal(actions.sync(&fixture.task, None)),
        ] {
            assert!(
                matches!(refused, Refusal::TaskClosed { cancelled: found, .. } if found == cancelled),
                "{refused:?}"
            );
        }
        assert_eq!(fixture.tree(), before);
    }
}

#[test]
fn takes_a_handover_as_finished_only_with_a_decision_of_the_last_round() {
    let folder = Folder::second_round("PASS", "PASS")
        .with("review/round-1/checklists.md", "bad\n")
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(2));
    let fixture = fixture(folder);
    assert!(matches!(fixture.stage(), Stage::Error(_)));
    fixture
        .actions()
        .cancel(&fixture.task, None, Via::Cli)
        .unwrap();
}

#[test]
fn reworks_once_the_spec_check_of_round_one_has_started() {
    // The spec check changed what has to be proved, so round 1 is no longer complete.
    let folder = Folder::built(&[])
        .reviewed(1, "CHANGES", "PASS")
        .checked(1)
        .without("review/round-1/acceptance.md");
    let fixture = fixture(folder);
    fixture.actions().rework(&fixture.task, "again").unwrap();
    assert!(fixture.has("review/round-2/review-human.md"));
}

#[test]
fn resumes_a_stopped_revision_that_another_problem_hides() {
    let folder = Folder::intent_approved()
        .with("revisions/1/spec.md", "old\n")
        .without("request.md");
    let fixture = fixture(folder);
    fixture
        .actions()
        .revise(&fixture.task, Target::Intent, "note", Via::Cli)
        .unwrap();
    assert!(
        fixture
            .read("revisions/1/revise-note.md")
            .contains("Target: spec\n")
    );
    assert!(fixture.has("intent.md"));
    assert!(!fixture.has("revisions/2"));
}

// req: FR-FAC-031 AC 1
#[test]
fn asks_for_a_review_before_it_looks_at_the_stage_of_a_rework() {
    // `needs-build` without any round.
    let task = fixture(Folder::spec_approved());
    let refused = refusal(task.actions().rework(&task.task, "note"));
    assert!(
        matches!(refused, Refusal::ReworkNoReview { .. }),
        "{refused:?}"
    );
    let task = fixture(Folder::intent_approved());
    let refused = refusal(task.actions().rework(&task.task, "note"));
    assert!(
        matches!(refused, Refusal::ReworkNoReview { .. }),
        "{refused:?}"
    );
    // An open entry of a factory step, with round 1 complete.
    let entry = visit_of("agent-failed");
    let task = fixture(Folder::clean().with("needs-human.md", entry));
    let before = task.tree();
    let refused = refusal(task.actions().rework(&task.task, "note"));
    assert!(matches!(refused, Refusal::NotAllowed { .. }), "{refused:?}");
    assert_eq!(task.tree(), before);
}

fn visit_of(reason: &str) -> String {
    format!(
        "# Needs human: a\n\n## Visit 1\nReason: {reason}\nStage: needs-build\n\
         Asked: 2026-12-03T10:15:00Z\nSource: argani\nQuestion: a?\nContext: b.\n"
    )
}

#[test]
fn keeps_what_a_stopped_revision_moved_and_stores_what_came_later_beside_it() {
    let entry = |note: &str| visit_of("agent-failed").replace("Context: b.", note);
    let folder = Folder::spec_approved()
        .with("needs-human.md", entry("Context: later."))
        .with("review/round-1/change.diff", "later\n")
        .with("revisions/1/spec.md", "old spec\n")
        .with("revisions/1/review/round-1/change.diff", "old\n")
        .with("revisions/1/needs-human.md", entry("Context: old."));
    let task = fixture(folder);
    let later = task.read("spec.md");
    task.actions()
        .revise(&task.task, Target::Spec, "note", Via::Cli)
        .unwrap();
    assert_eq!(task.read("revisions/1/spec.md"), "old spec\n");
    assert_eq!(task.read("revisions/1/spec-2.md"), later);
    assert_eq!(task.read("revisions/1/review/round-1/change.diff"), "old\n");
    assert_eq!(
        task.read("revisions/1/review-2/round-1/change.diff"),
        "later\n"
    );
    for (name, note) in [
        ("revisions/1/needs-human.md", "Context: old."),
        ("revisions/1/needs-human-2.md", "Context: later."),
    ] {
        let content = task.read(name);
        assert!(content.contains(note), "{content}");
        assert!(content.ends_with("Superseded: revision 1\n"), "{content}");
    }
    assert!(!task.has("spec.md") && !task.has("review"));
}

#[test]
fn keeps_a_note_with_fences_in_one_block() {
    let task = fixture(Folder::spec_approved());
    task.actions()
        .revise(&task.task, Target::Spec, "a\n~~~\nb", Via::Cli)
        .unwrap();
    assert!(
        task.read("revisions/1/revise-note.md")
            .ends_with("~~~~text\na\n~~~\nb\n~~~~\n")
    );
}

/// Puts every file of `folder` into the folder of the task.
fn work_on(task: &Fixture, folder: &Folder) {
    for (name, content) in &folder.0.files {
        write(&task.task.folder.join(name), content.as_deref().unwrap());
    }
}

// req: FR-ART-021 AC 2
#[test]
fn archives_the_open_entry_and_counts_the_new_rounds_from_the_start() {
    let used_up = entry(1, "review-rounds-used-up", Some(2), "argani", ANSWERED);
    let asked = entry(
        2,
        "agent-question",
        Some(2),
        "build.md",
        "Question: a?\nContext: b.",
    );
    let rounds = Folder::second_round("CHANGES", "PASS");
    let task = fixture(rounds.clone().visits(&[used_up, asked]));
    let actions = task.actions();
    let stage = actions
        .revise(&task.task, Target::Spec, "note", Via::Cli)
        .unwrap();
    assert_eq!(stage.stage, Stage::NeedsSpec);
    assert!(
        task.read("revisions/1/needs-human.md")
            .ends_with("Context: b.\nSuperseded: revision 1\n")
    );
    assert!(!task.has("needs-human.md") && !task.has("review"));

    work_on(&task, &rounds);
    actions.sync(&task.task, None).unwrap();
    let new = task.read("needs-human.md");
    assert_eq!(new.matches("## Visit ").count(), 1, "{new}");
    assert!(new.contains("Reason: review-rounds-used-up\n"), "{new}");
    assert!(new.contains("\nRound: 2\n"), "{new}");
}

// req: FR-ART-021 AC 4
#[test]
fn derives_the_stage_of_the_target_from_every_stage_after_it() {
    let intent_only = Folder::intent_approved();
    let spec = [
        Folder::spec_approved(),
        Folder::built(&[]),
        Folder::built(&[]).opened(1),
        Folder::clean(),
        Folder::second_round("CHANGES", "PASS"),
    ];
    for (folder, target) in std::iter::once((&intent_only, Target::Intent)).chain(
        spec.iter()
            .flat_map(|folder| [(folder, Target::Intent), (folder, Target::Spec)]),
    ) {
        let task = fixture(folder.clone());
        task.actions()
            .revise(&task.task, target, "note", Via::Cli)
            .unwrap();
        let expected = match target {
            Target::Intent => Stage::NeedsIntake,
            Target::Spec => Stage::NeedsSpec,
        };
        assert_eq!(task.stage(), expected, "{target:?}");
    }
}

/// The findings that the next spec check must handle, and its round.
fn outstanding(stage: Stage) -> (u32, Vec<u32>) {
    let Stage::NeedsSpecCheck { round, outstanding } = stage else {
        panic!("{stage:?}");
    };
    let notes = outstanding.iter().filter_map(|finding| match finding {
        Finding::HumanNote { round } => Some(*round),
        _ => None,
    });
    (round, notes.collect())
}

/// Round `round` of the human, reworked and reviewed without a finding.
fn reworked_round(rounds: &[u32], round: u32) -> Folder {
    Folder::built(rounds)
        .checked(round)
        .reviewed(round, "PASS", "PASS")
}

// req: FR-ART-022 AC 2
#[test]
fn asks_the_human_about_a_finding_of_the_reviewer_of_a_round_of_the_human() {
    let task = fixture(in_second_review());
    let actions = task.actions();
    actions.rework(&task.task, "Use one column").unwrap();
    work_on(&task, &reworked_round(&[1, 3], 3));
    task.put(
        "review/round-3/checklists.md",
        "# Checklists: round 3\n- code\n- ux\n",
    );
    task.put("review/round-3/review-ux.md", &review("CHANGES"));
    let stage = actions.sync(&task.task, None).unwrap();
    assert!(
        matches!(
            stage,
            Stage::NeedsHuman(Waiting::Open { round: Some(3), .. })
        ),
        "{stage:?}"
    );
}

// req: FR-ART-022 AC 4
#[test]
fn keeps_the_note_that_no_spec_check_has_seen_until_its_round_is_reworked() {
    let task = fixture(Folder::clean());
    let actions = task.actions();
    actions.rework(&task.task, "note A").unwrap();
    let stage = actions.rework(&task.task, "note B").unwrap();
    assert!(
        task.read("review/round-3/review-human.md")
            .contains("note B")
    );
    let (round, notes) = outstanding(stage);
    assert_eq!(round, 3);
    assert_eq!(notes, [2]);

    work_on(&task, &reworked_round(&[3], 3));
    let (round, notes) = outstanding(actions.rework(&task.task, "note C").unwrap());
    assert_eq!((round, notes), (4, Vec::new()));
}

#[test]
fn reports_the_target_and_the_number_of_the_revision_that_it_made() {
    for (folder, expected) in [
        (Folder::spec_approved(), (Target::Spec, 1)),
        (
            Folder::spec_approved()
                .with("revisions/1/revise-note.md", "x\n")
                .with("revisions/2/intent.md", "old\n"),
            (Target::Intent, 2),
        ),
    ] {
        let task = fixture(folder);
        let revised = task
            .actions()
            .revise(&task.task, Target::Spec, "note", Via::Cli)
            .unwrap();
        assert_eq!((revised.target, revised.number), expected);
        assert_eq!(revised.stage, task.stage());
    }
}

/// The task in Build, with its snapshot and the summary that its creation records.
fn building() -> Fixture {
    let task = fixture(Folder::spec_approved());
    snapshot_of(&task, "WEB-1");
    let summary = TaskSummary {
        code: "WEB-1".to_owned(),
        project: "web".to_owned(),
        title: task.task.title.clone(),
        column: Column::Intake.name().to_owned(),
        created_at: "2026-12-01T10:00:00.000Z".to_owned(),
        done_at: None,
        cancelled: false,
        continues: None,
    };
    let actions = task.actions();
    let project = "web".to_owned();
    let lock = actions.acquire(&Lock::Project { project }).unwrap();
    crate::ledger::record_created(&task.home, &summary, &lock).unwrap();
    drop(lock);
    task
}

#[test]
fn cancels_in_a_child_process() {
    in_child(|actions, task| {
        actions.cancel(task, Some("tidak jadi"), Via::Cli).unwrap();
    });
}

/// What a cancellation leaves, without the times: the files of the task, the events of its
/// history and of the ledger, and whether the snapshot is there.
fn left(task: &Fixture) -> (Vec<String>, Vec<Event>, Vec<String>, bool) {
    let artifacts = task.artifacts().into_iter();
    let files = artifacts
        .map(|(path, content)| {
            let name = path.strip_prefix(&task.task.folder).unwrap().display();
            format!("{name}: {}", String::from_utf8_lossy(&content))
        })
        .collect();
    let history = task.history().entries.into_iter();
    let events = history.map(|entry| entry.event).collect();
    let ledger = crate::ledger::read(&task.home).unwrap().entries;
    let ledger = ledger.iter().map(|entry| format!("{entry:?}")).collect();
    let project = task.home.project_folder("web");
    let snapshot =
        project.join("snapshot.json").exists() || snapshot::snapshot_folder(&project).exists();
    (files, events, ledger, snapshot)
}

#[test]
fn finishes_a_stopped_cancellation_once() {
    let child = "actions::direction::tests::cancels_in_a_child_process";
    let whole = building();
    whole
        .actions()
        .cancel(&whole.task, Some("tidak jadi"), Via::Cli)
        .unwrap();
    let mut expected = left(&whole);
    // The times of the two runs differ.
    expected.2 = expected.2.iter().map(|entry| timeless(entry)).collect();
    for again in ["cancel", "sync"] {
        let mut finished = 0;
        for operation in 1.. {
            let task = building();
            if finishes_in_child(&task, child, operation) {
                break;
            }
            if !task.has("cancel.md") {
                continue;
            }
            let written = task.read("cancel.md");
            let retry = || match again {
                "cancel" => task.actions().cancel(&task.task, Some("lain"), Via::Office),
                _ => task.actions().sync(&task.task, None),
            };
            finished += usize::from(retry().is_ok());
            assert_eq!(task.read("cancel.md"), written, "{again} {operation}");
            let mut found = left(&task);
            found.2 = found.2.iter().map(|entry| timeless(entry)).collect();
            assert_eq!(found, expected, "{again} {operation}");

            let before = (task.tree(), left(&task));
            assert_eq!(refusal(retry()), closed(true), "{again} {operation}");
            assert_eq!((task.tree(), left(&task)), before, "{again} {operation}");
        }
        assert!(finished > 0, "{again}");
    }
}

/// `text` with every time of the form `2026-12-05T10:00:00.000Z` blanked.
fn timeless(text: &str) -> String {
    let mut words: Vec<&str> = text.split('"').collect();
    for word in &mut words {
        if word.len() == 24 && word.ends_with('Z') && word.as_bytes()[10] == b'T' {
            *word = "";
        }
    }
    words.join("\"")
}

#[test]
fn leaves_a_whole_cancellation_closed_beside_what_it_cannot_read() {
    let task = building();
    task.actions().cancel(&task.task, None, Via::Cli).unwrap();
    let newer = task.home.project_folder("web").join("snapshot.json");
    fs::write(&newer, r#"{"schemaVersion":2}"#).unwrap();
    let is_closed = || {
        let cancelled = task.actions().cancel(&task.task, None, Via::Cli);
        assert_eq!(refusal(cancelled), closed(true));
        let synced = task.actions().sync(&task.task, None);
        assert_eq!(refusal(synced), closed(true));
    };

    is_closed();
    assert_eq!(
        fs::read_to_string(&newer).unwrap(),
        r#"{"schemaVersion":2}"#
    );
    let ledger = task.home.ledger_file();
    fs::remove_file(&ledger).unwrap();
    fs::create_dir(&ledger).unwrap();
    is_closed();
}

/// The creation of a task only warns when it cannot record the summary.
#[test]
fn finishes_a_stopped_cancellation_of_a_task_without_a_summary() {
    let task = fixture(Folder::spec_approved().with("cancel.md", "# Cancelled: a\n"));
    assert!(crate::ledger::read(&task.home).unwrap().entries.is_empty());

    task.actions().cancel(&task.task, None, Via::Cli).unwrap();

    let ledger = crate::ledger::read(&task.home).unwrap();
    let state = ledger.tasks()[&("web", "WEB-1")];
    assert!(state.summary.unwrap().cancelled);
    let again = task.actions().cancel(&task.task, None, Via::Cli);
    assert_eq!(refusal(again), closed(true));
}

/// A `link` of a stopped cancellation records the summary and leaves the snapshot.
#[test]
fn takes_away_the_snapshot_that_a_cancelled_task_still_has() {
    let task = building();
    task.actions().cancel(&task.task, None, Via::Cli).unwrap();
    let project = snapshot_of(&task, "WEB-1");

    task.actions().sync(&task.task, None).unwrap();

    assert!(!project.join("snapshot.json").exists());
}

#[test]
fn takes_a_task_back_to_the_intake_while_a_question_about_the_spec_is_open() {
    let asked = visit("").replace("Source: build.md", "Source: spec.md");
    let fixture = fixture(Folder::spec_approved().with("needs-human.md", asked));

    let after = fixture
        .actions()
        .revise(&fixture.task, Target::Intent, "note", Via::Cli)
        .unwrap();

    assert_eq!(after.stage.name(), "needs-intake");
    let archived = fixture.read("revisions/1/needs-human.md");
    assert!(
        archived.ends_with("Context: b.\nSuperseded: revision 1\n"),
        "{archived}"
    );
}
