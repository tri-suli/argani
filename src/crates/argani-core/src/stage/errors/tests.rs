//! Rules 1 to 3, the error messages, and what every input has in common.

use crate::stage::tests::*;

// req: FR-ART-018 AC 1
#[test]
fn rule_1_stops_at_what_cannot_be_read() {
    let error = |name: &str| Stage::Error(TaskProblem::Unreadable(Some(name.to_owned())));
    let folder = Folder::intent_approved();
    for name in ["intent.md", "request.md", "cancel.md", "notes/a.md"] {
        stage_is(
            &folder.clone().unreadable(name),
            error(name),
            Column::NeedsHuman,
        );
    }
    for name in [
        "needs-human.md",
        "handover.md",
        "review/round-1/checklists.md",
    ] {
        stage_is(
            &folder.clone().with(name, vec![0xff]),
            error(name),
            Column::NeedsHuman,
        );
    }
    let malformed = "review/round-1/checklists.md";
    stage_is(
        &folder.clone().with(malformed, "code\n"),
        error(malformed),
        Column::NeedsHuman,
    );
    assert_eq!(
        derive(None, Some(&project_with(""))),
        Stage::Error(TaskProblem::Unreadable(None))
    );
    assert_eq!(
        derive(Some(&folder.0), None),
        Stage::Error(TaskProblem::ConfigUnreadable)
    );
}

// req: FR-ART-018 AC 1
#[test]
fn rule_2_puts_a_cancelled_task_in_done() {
    let folder = Folder::intent_approved().with("cancel.md", "# Cancelled: a\n");
    stage_is(&folder, Stage::Cancelled, Column::Done);
}

#[test]
fn rule_1_comes_before_rule_2_and_rule_2_before_rule_3() {
    let cancelled = Folder::new().with("cancel.md", "x").without("request.md");
    assert_eq!(cancelled.stage(), Stage::Cancelled);
    let broken = cancelled.with("review/round-1/checklists.md", "x");
    assert_eq!(broken.stage().name(), "error");
}

// req: FR-ART-018 AC 1
#[test]
fn rule_3_wants_the_request() {
    stage_is(
        &Folder::new().without("request.md"),
        Stage::Error(TaskProblem::RequestMissing),
        Column::NeedsHuman,
    );
}

// req: FR-ART-018 AC 1
#[test]
fn rule_3_stops_at_a_revision_without_its_note() {
    let stopped = |number| Stage::Error(TaskProblem::RevisionStopped { number });
    let folder = Folder::new().with("revisions/1/spec.md", "old");
    stage_is(&folder, stopped(1), Column::NeedsHuman);
    let done = folder.with("revisions/1/revise-note.md", "note");
    assert_eq!(done.stage(), Stage::NeedsIntake);
    let loose = done.clone().with("revisions/loose", "x");
    assert_eq!(loose.stage(), Stage::NeedsIntake);
    let again = done.with("revisions/2/intent.md", "old");
    assert_eq!(again.stage(), stopped(2));
    // Only the highest revision counts, and an empty folder is not in the snapshot's files.
    let later = again.with("revisions/3/revise-note.md", "note");
    assert_eq!(later.stage(), Stage::NeedsIntake);
}

// req: FR-ART-012 AC 6, FR-ART-018 AC 1
#[test]
fn rule_3_refuses_a_round_that_the_flow_cannot_make() {
    let invalid = |folder: &str| {
        Stage::Error(TaskProblem::InvalidRound {
            folder: folder.to_owned(),
        })
    };
    // A file named like a round folder is no round.
    let file = Folder::clean().with("review/round-9", "x");
    assert_eq!(file.stage(), Stage::NeedsDecision { round: 1 });
    let third = Folder::second_round("CHANGES", "PASS").with("review/round-3/change.diff", "d");
    stage_is(&third, invalid("review/round-3"), Column::NeedsHuman);
    let unchecked = Folder::built(&[]).reviewed(1, "CHANGES", "PASS").opened(2);
    assert_eq!(unchecked.stage(), invalid("review/round-2"));
    let gap = Folder::built(&[]).noted(2);
    assert_eq!(gap.stage(), invalid("review/round-2"));
    let zero = Folder::built(&[]).with("review/round-0/change.diff", "d");
    assert_eq!(zero.stage(), invalid("review/round-0"));
    let named = Folder::built(&[]).with("review/round-01/change.diff", "d");
    assert_eq!(named.stage(), invalid("review/round-01"));
}

#[test]
fn names_the_stage_column_and_reason() {
    for (stage, name, column, reason) in [
        (Stage::Done, "done", "Done", None),
        (Stage::Cancelled, "cancelled", "Done", None),
        (
            Stage::Error(TaskProblem::UnknownLayout),
            "error",
            "Needs human",
            Some("task-unreadable"),
        ),
        (Stage::NeedsIntake, "needs-intake", "Intake", None),
        (
            Stage::NeedsIntentFix { number: 1 },
            "needs-intent-fix",
            "Intake",
            None,
        ),
        (
            Stage::NeedsIntentApproval,
            "needs-intent-approval",
            "Intake",
            None,
        ),
        (spec_check_of(1, &[]), "needs-spec-check", "Build", None),
        (Stage::NeedsSpec, "needs-spec", "Spec", None),
        (
            Stage::NeedsSpecFix { number: 1 },
            "needs-spec-fix",
            "Spec",
            None,
        ),
        (
            Stage::NeedsSpecApproval,
            "needs-spec-approval",
            "Spec",
            None,
        ),
        (Stage::NeedsBuild, "needs-build", "Build", None),
        (
            Stage::NeedsRework { round: 1 },
            "needs-rework",
            "Build",
            None,
        ),
        (
            Stage::NeedsReview { round: 1 },
            "needs-review",
            "Review",
            None,
        ),
        (
            Stage::NeedsDecision { round: 1 },
            "needs-decision",
            "Approve",
            None,
        ),
        (
            Stage::NeedsHandover { round: 1 },
            "needs-handover",
            "Approve",
            None,
        ),
        (
            round_problems(2, false),
            "needs-human",
            "Needs human",
            Some("review-rounds-used-up"),
        ),
    ] {
        assert_eq!(
            (stage.name(), stage.column().name(), stage.reason()),
            (name, column, reason)
        );
    }
    for column in [
        Column::Intake,
        Column::Spec,
        Column::Build,
        Column::Review,
        Column::Approve,
    ] {
        assert!(!column.name().is_empty());
    }
}

#[test]
fn says_why_a_task_cannot_be_read_and_what_to_do() {
    let folder = Path::new("/h/01-a");
    let config = Path::new("/h/project.json");
    let text = |problem: TaskProblem| {
        let (cause, action) = problem.message(Language::En, "WEB-1", folder, config);
        format!("{cause} {action}")
    };
    let cannot = "Task WEB-1 cannot be read:";
    let cancel = "or cancel the task: /argani:task cancel WEB-1.";
    for (problem, expected) in [
        (
            TaskProblem::ConfigUnreadable,
            format!("{cannot} /h/project.json cannot be read. Fix /h/project.json."),
        ),
        (
            TaskProblem::Unreadable(Some("spec.md".to_owned())),
            format!("{cannot} /h/01-a/spec.md cannot be read. Fix /h/01-a/spec.md."),
        ),
        (
            TaskProblem::Unreadable(None),
            format!("{cannot} /h/01-a cannot be read. Fix /h/01-a."),
        ),
        (
            TaskProblem::RequestMissing,
            format!("{cannot} /h/01-a/request.md is missing. Fix /h/01-a/request.md, {cancel}"),
        ),
        (
            TaskProblem::RevisionStopped { number: 2 },
            format!(
                "{cannot} revision 2 stopped before it finished. Run /argani:task revise WEB-1 \
                 <note> (write the note again; the earlier note was not saved)."
            ),
        ),
        (
            TaskProblem::InvalidRound {
                folder: "review/round-3".to_owned(),
            },
            format!(
                "{cannot} /h/01-a/review/round-3 is not a valid round. \
                 Fix /h/01-a/review/round-3, {cancel}"
            ),
        ),
        (
            TaskProblem::UnknownLayout,
            format!(
                "{cannot} the task files in /h/01-a do not match any known state. \
                 Fix /h/01-a, {cancel}"
            ),
        ),
    ] {
        assert_eq!(text(problem), expected);
    }
    let (cause, _) = TaskProblem::RequestMissing.message(Language::Id, "WEB-1", folder, config);
    assert!(cause.starts_with("Task WEB-1 tidak terbaca"), "{cause}");
}

// req: FR-ARC-003 AC 2
#[test]
fn derives_every_mix_of_broken_and_missing_files_without_a_panic_and_the_same_each_time() {
    // Built in memory: the function has no file system to read.
    let names = [
        "request.md",
        "intent.md",
        "spec.md",
        "verification.md",
        "plan.md",
        "build.md",
        "decision.md",
        "handover.md",
        "needs-human.md",
        "cancel.md",
        "returns/intent-1.md",
        "returns/spec-4000000000.md",
        "revisions/1/spec.md",
        "review/round-1/checklists.md",
        "review/round-1/change.diff",
        "review/round-1/review-code.md",
        "review/round-1/review-human.md",
        "review/round-1/acceptance.md",
        "review/round-1/spec-before.md",
        "review/round-1/spec-check.md",
        "review/round-1/drift.md",
        "review/round-2/review-human.md",
        "review/round-4294967295/drift.md",
        "review/round-x/a",
        "review/loose.md",
    ];
    let full = Folder::second_round("CHANGES", "FAIL")
        .with("decision.md", decision("APPROVE", 2))
        .with("handover.md", handover(2));
    let damaged: [Option<&[u8]>; 7] = [
        None,
        Some(b""),
        Some(b"\xff\xfe"),
        Some(b"Status: draft\n## Visit 1\n## AC-1\nResult: FAIL\n"),
        Some(b"## Questions for human\nQuestion: a?\nRound: 4294967295\n"),
        Some(b"```\n<!--"),
        Some(b"Return: 99999999999\n"),
    ];
    let project = project_with("");
    let check = |folder: &Folder| {
        let first = derive(Some(&folder.0), Some(&project));
        assert_eq!(derive(Some(&folder.0), Some(&project)), first);
    };
    for base in [Folder::new(), Folder::built(&[1]), full] {
        for (index, name) in names.iter().enumerate() {
            check(&base.clone().without(name));
            for content in damaged {
                let mut folder = base.clone();
                folder
                    .0
                    .files
                    .insert((*name).to_owned(), content.map(<[u8]>::to_vec));
                check(&folder);
                let other = names[(index + 7) % names.len()];
                check(&folder.without(other));
            }
        }
    }
}

#[test]
fn derives_the_same_a_thousand_times() {
    let project = project_with("");
    let broken = Folder::built(&[1]).with("spec.md", "Status: draft\n");
    for folder in [
        Folder::new(),
        Folder::spec_approved(),
        Folder::clean(),
        Folder::second_round("CHANGES", "FAIL"),
        broken,
    ] {
        let first = derive(Some(&folder.0), Some(&project));
        for _ in 0..1000 {
            assert_eq!(derive(Some(&folder.0), Some(&project)), first);
        }
    }
}

// req: FR-ARC-003 AC 3
#[test]
fn ignores_the_files_of_the_board() {
    let task = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let write = |name: &str, content: &str| {
        fs::write(task.path().join(name), content).unwrap_or_else(|error| panic!("{error}"));
    };
    let stage = || {
        let snapshot = TaskSnapshot::read(task.path()).unwrap_or_else(|error| panic!("{error:?}"));
        derive(Some(&snapshot), Some(&project_with("")))
    };
    write("request.md", "a");
    write("intent.md", &intent("draft"));
    let before = stage();
    for name in ["task.json", "history.jsonl", "ratings.jsonl"] {
        write(name, "\u{0}not json");
    }
    assert_eq!(stage(), before);
    assert_eq!(before, Stage::NeedsIntentApproval);
}

// req: FR-BRD-022 AC 3
#[test]
fn keeps_the_stage_without_the_files_and_the_claim_of_the_board() {
    let project_folder = tempfile::tempdir().unwrap_or_else(|error| panic!("{error}"));
    let task = project_folder.path().join("tasks/01-a");
    let write = |path: &Path, content: &str| {
        let parent = path.parent().unwrap_or(path);
        fs::create_dir_all(parent).unwrap_or_else(|error| panic!("{error}"));
        fs::write(path, content).unwrap_or_else(|error| panic!("{error}"));
    };
    let stage = || {
        let snapshot = TaskSnapshot::read(&task).unwrap_or_else(|error| panic!("{error:?}"));
        derive(Some(&snapshot), Some(&project_with("")))
    };
    let board = [
        task.join("task.json"),
        task.join("history.jsonl"),
        task.join("ratings.jsonl"),
        project_folder.path().join("claims/1.json"),
    ];
    write(&task.join("request.md"), "a");
    write(&task.join("intent.md"), &intent("draft"));
    for path in &board {
        write(path, "{}");
    }
    let before = stage();
    assert_eq!(before, Stage::NeedsIntentApproval);
    for path in &board {
        write(path, "\u{0}not json");
    }
    assert_eq!(stage(), before);
    for path in &board {
        fs::remove_file(path).unwrap_or_else(|error| panic!("{error}"));
    }
    assert_eq!(stage(), before);
}

#[test]
fn an_answered_entry_that_asks_nothing_does_not_break_the_task() {
    let entry = |answer: &str| {
        let asked = visit(1, "question", None, "spec.md", answer);
        let folder = Folder::intent_approved().visits(&[asked.replace("Question: a?\n", "")]);
        derive(Some(&folder.0), Some(&project_with("")))
    };
    let unreadable = TaskProblem::Unreadable(Some("needs-human.md".to_owned()));
    assert_eq!(entry(""), Stage::Error(unreadable));
    assert_eq!(entry(ANSWERED).name(), "needs-spec");
}
