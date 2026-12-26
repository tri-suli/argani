use crate::actions::Refusal;
use crate::actions::direction::{Target, Via};
use crate::actions::testing::{Fixture, environment, finishes_in_child, fixture, in_child, write};
use crate::actions::{Answer, Reply};
use crate::stage::tests::{
    Folder, build, finding, human_verification, spec, spec_check as spec_check_of_round,
    verification,
};
use crate::stage::{Finding, Stage};

#[test]
fn keeps_each_copy_once_and_only_during_a_spec_check() {
    let folder = Folder::built(&[1])
        .reviewed(1, "CHANGES", "PASS")
        .checked(1);
    let fixture = fixture(folder.opened(2));
    let actions = fixture.actions();
    let before = fixture.artifacts();
    actions.sync(&fixture.task, None).unwrap();
    assert_eq!(fixture.artifacts(), before);

    actions.rework(&fixture.task, "note").unwrap();
    let (spec, verification) = (fixture.read("spec.md"), fixture.read("verification.md"));
    let stage = actions.sync(&fixture.task, None).unwrap();
    assert_eq!(stage.name(), "needs-spec-check");
    assert_eq!(fixture.read("review/round-3/spec-before.md"), spec);
    assert_eq!(
        fixture.read("review/round-3/verification-before.md"),
        verification
    );
    // The writer changes the spec; the copy stays what it was.
    fixture.put("spec.md", "changed\n");
    actions.sync(&fixture.task, None).unwrap();
    assert_eq!(fixture.read("review/round-3/spec-before.md"), spec);
    // A copy is enough for a second note to be taken.
    assert!(!matches!(
        actions.rework(&fixture.task, "more"),
        Err(crate::actions::Error::Refused(
            Refusal::ReworkNoReview { .. }
        ))
    ));
}

#[test]
fn copies_only_what_is_there() {
    let folder = Folder::built(&[1])
        .reviewed(1, "CHANGES", "PASS")
        .checked(1)
        .opened(2);
    let fixture = fixture(folder);
    let actions = fixture.actions();
    actions.rework(&fixture.task, "note").unwrap();
    std::fs::remove_file(fixture.task.folder.join("verification.md")).unwrap();
    let stage = actions.sync(&fixture.task, None).unwrap();
    assert_eq!(stage.name(), "needs-spec-check");
    assert!(fixture.has("review/round-3/spec-before.md"));
    assert!(!fixture.has("review/round-3/verification-before.md"));
}

fn found_and_not_copied() -> Fixture {
    fixture(Folder::built(&[]).reviewed(1, "CHANGES", "PASS"))
}

#[test]
fn syncs_in_a_child_process() {
    in_child(|actions, task| {
        actions.sync(task, None).unwrap();
    });
}

// req: FR-ART-029 AC 8
#[test]
fn copies_the_documents_of_a_spec_check_once_even_after_a_stop() {
    let task = found_and_not_copied();
    let before = task.tree();
    assert_eq!(task.stage().name(), "needs-spec-check");
    assert_eq!(task.tree(), before);

    task.actions().sync(&task.task, None).unwrap();
    let (spec, verification) = (task.read("spec.md"), task.read("verification.md"));
    assert_eq!(task.read("review/round-1/spec-before.md"), spec);
    assert_eq!(
        task.read("review/round-1/verification-before.md"),
        verification
    );
    task.put("verification.md", "changed\n");
    task.actions().sync(&task.task, None).unwrap();
    assert_eq!(
        task.read("review/round-1/verification-before.md"),
        verification
    );

    let mut between = 0;
    for operation in 1.. {
        let task = found_and_not_copied();
        let child = "actions::spec_check::tests::syncs_in_a_child_process";
        if finishes_in_child(&task, child, operation) {
            break;
        }
        let copied = |name: &str| task.has(&format!("review/round-1/{name}"));
        if !copied("spec-before.md") || copied("verification-before.md") {
            continue;
        }
        between += 1;
        // A second copy of the spec would take this.
        task.put("spec.md", "changed\n");
        task.actions().sync(&task.task, None).unwrap();
        assert_eq!(task.read("review/round-1/spec-before.md"), spec);
        assert_eq!(
            task.read("review/round-1/verification-before.md"),
            verification
        );
    }
    assert!(between > 0);
}

/// Writes every file of `folder` but the request into the task.
fn add(task: &Fixture, folder: Folder) {
    for (name, content) in &folder.0.files {
        if name != "request.md" {
            write(&task.task.folder.join(name), content.as_deref().unwrap());
        }
    }
}

/// Answers the entry that the task waits with, and returns the findings of the spec check that
/// follows with its round.
fn note_and_findings(task: &Fixture) -> (u32, Vec<Finding>) {
    task.actions().sync(&task.task, None).unwrap();
    let note = Answer {
        visit: None,
        reply: Reply::Note("Fix the form.".to_owned()),
        via: Via::Cli,
    };
    task.actions()
        .answer(&task.task, &note, &environment())
        .unwrap();
    spec_check(task)
}

fn spec_check(task: &Fixture) -> (u32, Vec<Finding>) {
    match task.actions().sync(&task.task, None).unwrap() {
        Stage::NeedsSpecCheck { round, outstanding } => (round, outstanding),
        other => panic!("{other:?}"),
    }
}

// req: FR-ART-029 AC 10
#[test]
fn takes_the_findings_of_round_1_into_a_round_of_the_human_until_it_is_reworked() {
    let two = "CHANGES\n- [Important] a.html:1 - What: x Why: y Fix: z\n\
               - [Important] b.html:2 - What: u Why: v Fix: w\n=== END OF REVIEW ===\n";
    let folder = Folder::built(&[])
        .reviewed(1, "CHANGES", "PASS")
        .with("review/round-1/review-code.md", two)
        .checked(1);
    let task = fixture(folder);
    task.actions().rework(&task.task, "note").unwrap();

    let (round, outstanding) = spec_check(&task);

    let items = [
        "- [Important] a.html:1 - What: x Why: y Fix: z",
        "- [Important] b.html:2 - What: u Why: v Fix: w",
    ];
    let both = Finding::Review {
        round: 1,
        file: "review/round-1/review-code.md".to_owned(),
        items: items.map(str::to_owned).to_vec(),
    };
    assert_eq!((round, outstanding), (2, vec![both]));

    add(&task, Folder::built(&[]).checked(2));
    task.put("build.md", &build(&[2]));
    add(&task, Folder::built(&[2]).reviewed(2, "PASS", "PASS"));
    task.actions().rework(&task.task, "again").unwrap();
    assert_eq!(spec_check(&task), (3, vec![]));
}

// req: FR-ART-029 AC 11
#[test]
fn takes_the_findings_of_round_2_into_the_round_that_a_note_opens() {
    let task = fixture(Folder::second_round("CHANGES", "FAIL"));

    let found = note_and_findings(&task);

    let failed = Finding::Criterion {
        round: 2,
        criterion: 2,
    };
    assert_eq!(found, (3, vec![finding(2), failed]));
}

// req: FR-ART-029 AC 15
#[test]
fn takes_the_failed_criterion_of_round_3_and_not_its_note_into_round_4() {
    let task = fixture(Folder::second_round("CHANGES", "PASS"));
    assert_eq!(note_and_findings(&task).0, 3);
    add(&task, Folder::built(&[1]).checked(3));
    task.put("build.md", &build(&[1, 3]));
    add(&task, Folder::built(&[1, 3]).reviewed(3, "PASS", "FAIL"));

    let found = note_and_findings(&task);

    let failed = Finding::Criterion {
        round: 3,
        criterion: 2,
    };
    assert_eq!(found, (4, vec![failed]));
}

/// A round 1 with a screenshot and a finding of the `ux` checklist, synced, and then the method
/// of the criterion that `npm test` checked changed to `method` (S-9).
fn method_changed(human: bool) -> Fixture {
    let ux = "CHANGES\n- [Important] a.html:1 - What: x Why: y Fix: z\n=== END OF REVIEW ===\n";
    let checks = "# Checklists: round 1\n- code\n- ux\n";
    let base = match human {
        true => human_verification(),
        false => verification(),
    };
    let folder = Folder::built(&[])
        .with("verification.md", base)
        .reviewed(1, "PASS", "PASS")
        .with("review/round-1/checklists.md", checks)
        .with("review/round-1/review-ux.md", ux);
    let task = fixture(folder);
    if human {
        // The result of an action of the human is not there before it is asked for.
        let acceptance = task.read("review/round-1/acceptance.md");
        let (first, _) = acceptance.split_once("## AC-2").unwrap();
        let without = format!("{first}=== END OF ACCEPTANCE ===\n");
        task.put("review/round-1/acceptance.md", &without);
        std::fs::remove_dir_all(task.task.folder.join("review/round-1/evidence")).unwrap();
    }
    assert_eq!(task.stage().name(), "needs-spec-check", "{human}");
    task.actions().sync(&task.task, None).unwrap();
    let old = task.read("verification.md");
    let quote = "Method: agent-check\nCheck: the form sends\nEvidence: quote";
    let command = "Method: command\nRun: npm test -- contact";
    let changed = match human {
        // The action of the human becomes a command that an agent runs.
        true => {
            let (first, rest) = old.split_once("Method: human-action").unwrap();
            let end = rest.find("=== END").unwrap();
            format!("{first}{command}\n\n{}", &rest[end..])
        }
        false => old.replace(command, quote),
    };
    assert_ne!(changed, old);
    task.put("verification.md", &changed);
    task
}

/// The steps after the change: the spec check passes, the spec waits for its approval, and the
/// build takes the findings in.
fn walk(task: &Fixture, step: usize) {
    if step >= 1 {
        task.put("review/round-1/spec-check.md", &spec_check_of_round(1));
        task.put("spec.md", &spec("draft"));
    }
    if step >= 2 {
        task.actions()
            .approve(&task.task, Target::Spec, None, &environment())
            .unwrap();
    }
    if step >= 3 {
        task.put("build.md", &build(&[1]));
    }
}

// req: FR-ART-018 AC 9
#[test]
fn checks_a_changed_method_before_the_next_round_and_never_decides_on_the_old_one() {
    let expected = [
        ("needs-spec-check", true),
        ("needs-spec-approval", false),
        ("needs-rework", true),
        ("needs-review", true),
    ];
    for human in [false, true] {
        for (step, (name, rework_taken)) in expected.into_iter().enumerate() {
            let task = method_changed(human);
            walk(&task, step);
            let stage = task.actions().sync(&task.task, None).unwrap();
            assert_eq!(stage.name(), name, "{human} {step}: {stage:?}");
            if let Stage::NeedsReview { round, .. } = stage {
                assert_eq!(round, 2, "{human}");
            }
            let taken = task.actions().rework(&task.task, "note").is_ok();
            assert_eq!(taken, rework_taken, "{human} {step}");
        }
    }
}

/// The rework part of FR-ART-012 AC 8.
#[test]
fn takes_a_round_folder_without_a_file_as_not_opened() {
    let folder = Folder::built(&[1])
        .reviewed(1, "CHANGES", "PASS")
        .checked(1)
        .opened(2);
    let task = fixture(folder);
    let before = task.stage();
    std::fs::create_dir(task.task.folder.join("review/round-3")).unwrap();
    assert_eq!(task.stage(), before);

    task.actions().rework(&task.task, "note").unwrap();

    assert!(task.has("review/round-3/review-human.md"));
    assert!(!task.has("review/round-4"));
}
