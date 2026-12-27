use super::super::testing::{
    Fixture, environment, finishes_in_child, fixture, fixture_with, in_child, refusal,
};
use super::*;
use crate::actions::direction::Target;

const DRAFT: &str = "Status: draft";
use super::super::direction::Via;
use crate::home::{ClaimAction, Column as Board, Entry, Event};
use crate::stage::tests::{Folder, human_verification};

/// Approves the document of the stage with a `PATH` that has only `npm`.
fn approve(fixture: &Fixture) -> Result<Stage> {
    let target = match fixture.stage().column() {
        Column::Intake => Target::Intent,
        _ => Target::Spec,
    };
    approve_document(fixture, target)
}

fn approve_document(fixture: &Fixture, target: Target) -> Result<Stage> {
    fixture
        .actions()
        .approve(&fixture.task, target, None, &environment())
}

fn keys(refusal: Refusal) -> Vec<&'static str> {
    match refusal {
        Refusal::Violations(found) => found.iter().map(|found| found.key.name()).collect(),
        other => panic!("{other:?}"),
    }
}

/// The file of `folder`, turned back into a draft.
fn drafted(folder: &Folder, name: &str) -> String {
    let content = String::from_utf8(folder.0.files[name].clone().unwrap()).unwrap();
    let status = content
        .lines()
        .find(|line| line.starts_with("Status: "))
        .unwrap();
    content.replacen(status, DRAFT, 1)
}

/// The task with its approved intent, and a draft of its spec.
fn draft_spec() -> Folder {
    let folder = Folder::spec_approved();
    let draft = drafted(&folder, "spec.md");
    folder.with("spec.md", draft)
}

#[test]
fn approves_the_spec_that_waits_for_it() {
    let fixture = fixture(draft_spec());
    assert_eq!(fixture.stage(), Stage::NeedsSpecApproval);
    assert_eq!(approve(&fixture).unwrap(), Stage::NeedsBuild);
    assert!(
        fixture
            .read("spec.md")
            .contains("\nStatus: approved by argani on 2026-12-05\n")
    );
}

#[test]
fn approves_the_intent_that_waits_for_it() {
    let folder = Folder::intent_approved();
    let draft = drafted(&folder, "intent.md");
    let folder = folder.with("intent.md", draft);
    let fixture = fixture(folder);
    assert_eq!(fixture.stage(), Stage::NeedsIntentApproval);
    assert_eq!(approve(&fixture).unwrap(), Stage::NeedsSpec);
}

// req: FR-ART-017 AC 2
#[test]
fn refuses_a_spec_whose_verification_misses_a_criterion() {
    let verification =
        String::from_utf8(draft_spec().0.files["verification.md"].clone().unwrap()).unwrap();
    let cut = verification.split("## AC-2").next().unwrap();
    let folder = draft_spec().with(
        "verification.md",
        format!("{cut}=== END OF VERIFICATION ===\n"),
    );
    let fixture = fixture(folder);
    let before = fixture.tree();
    let found = keys(refusal(approve(&fixture)));
    assert!(found.contains(&"verification-entry-missing"), "{found:?}");
    assert_eq!(fixture.tree(), before);
}

// req: FR-ART-017 AC 3
#[test]
fn refuses_a_command_that_is_not_there_and_leaves_the_stage() {
    let verification =
        String::from_utf8(draft_spec().0.files["verification.md"].clone().unwrap()).unwrap();
    let changed = verification.replace("npm test", "tidakada-xyz");
    assert_ne!(changed, verification);
    let fixture = fixture(draft_spec().with("verification.md", changed));
    let before = fixture.tree();
    let found = keys(refusal(approve(&fixture)));
    assert_eq!(found, ["ac-command-not-found"]);
    assert_eq!(fixture.tree(), before);
    assert_eq!(fixture.stage(), Stage::NeedsSpecApproval);
}

// req: FR-ART-017 AC 1
#[test]
fn refuses_an_intent_with_a_question() {
    let folder = Folder::intent_approved();
    let asked = drafted(&folder, "intent.md").replace(
        "## Questions for human\nNone",
        "## Questions for human\nQuestion: Which one?\nContext: Two fit.",
    );
    assert!(asked.contains("Which one?"));
    let fixture = fixture(folder.with("intent.md", asked));
    let before = fixture.tree();
    refusal(approve(&fixture));
    assert_eq!(fixture.tree(), before);
    assert!(fixture.read("intent.md").contains(DRAFT));
}

#[test]
fn approves_nothing_that_does_not_wait_for_it() {
    let built = fixture(Folder::built(&[]));
    assert_eq!(
        refusal(approve(&built)),
        Refusal::NotAllowed {
            task: built.task.code.clone(),
            column: Column::Review,
        }
    );
    // Approved already.
    let approved = fixture(Folder::intent_approved());
    assert!(matches!(
        refusal(approve(&approved)),
        Refusal::NotAllowed { .. } | Refusal::Violations(_)
    ));
}

#[test]
fn approves_nothing_while_the_intent_waits_for_a_fix() {
    let returned = "# Intent return: a\n\nReturn: 1\n\n## Problems\n\
        - intent.md AC-1 - Problem: vague Why: cannot plan\n\n=== END OF RETURN ===\n";
    let fixture = fixture(Folder::intent_approved().with("returns/intent-1.md", returned));
    assert!(matches!(
        refusal(approve(&fixture)),
        Refusal::NotAllowed {
            column: Column::Intake,
            ..
        }
    ));
}

#[test]
fn leaves_the_approval_of_a_declared_point_to_the_human() {
    let settings = serde_json::json!({ "approvalPoints": ["spec"] });
    let task = fixture_with(draft_spec(), settings);
    let before = task.tree();
    let refused = refusal(approve(&task));
    assert!(matches!(refused, Refusal::NotAllowed { .. }), "{refused:?}");
    assert_eq!(task.tree(), before);
}

#[test]
fn replaces_the_status_line_of_the_head_and_nothing_that_looks_like_it() {
    let folder = Folder::intent_approved();
    let draft =
        drafted(&folder, "intent.md").replace(DRAFT, "<!-- Status: draft -->\nStatus:   draft");
    let task = fixture(folder.with("intent.md", draft.clone()));
    assert_eq!(task.stage(), Stage::NeedsIntentApproval);
    approve(&task).unwrap();
    assert_eq!(
        task.read("intent.md"),
        draft.replace(
            "Status:   draft",
            "Status: approved by argani on 2026-12-05"
        )
    );
}

#[test]
fn approves_only_the_document_that_the_caller_named() {
    let intent = Folder::intent_approved();
    let draft = drafted(&intent, "intent.md");
    for (folder, other) in [
        (intent.with("intent.md", draft), Target::Spec),
        (draft_spec(), Target::Intent),
    ] {
        let task = fixture(folder);
        let before = task.tree();
        let refused = refusal(approve_document(&task, other));
        assert!(matches!(refused, Refusal::NotAllowed { .. }), "{refused:?}");
        assert_eq!(task.tree(), before);
    }
}

#[test]
fn approves_in_a_child_process() {
    in_child(|actions, task| {
        actions
            .approve(task, Target::Spec, None, &environment())
            .unwrap();
    });
}

/// The `criteria` of each notice of the history.
fn notices(task: &Fixture) -> Vec<Option<Vec<String>>> {
    let entries = task.history().entries.into_iter();
    entries
        .filter_map(|entry| match entry.event {
            Event::Notice { criteria, .. } => Some(criteria),
            _ => None,
        })
        .collect()
}

fn record(task: &Fixture, event: Event) {
    let ts = std::time::SystemTime::now().into();
    let line = serde_json::to_string(&Entry { ts, event }).unwrap();
    let file = "history.jsonl";
    let before = if task.has(file) {
        task.read(file)
    } else {
        String::new()
    };
    task.put(file, &format!("{before}{line}\n"));
}

#[test]
fn gives_no_notice_without_a_criterion_of_the_human() {
    let task = fixture(draft_spec());
    approve(&task).unwrap();
    assert_eq!(notices(&task), []);
}

#[test]
fn gives_a_new_notice_to_the_approval_that_follows_a_revision() {
    let folder = draft_spec().with("verification.md", human_verification());
    let task = fixture(folder.clone());
    approve(&task).unwrap();
    task.actions()
        .revise(&task.task, Target::Spec, "lebih singkat", Via::Cli)
        .unwrap();
    for name in ["spec.md", "verification.md"] {
        task.put(name, &String::from_utf8_lossy(&folder.text(name)));
    }

    approve(&task).unwrap();

    let expected = Some(vec!["AC-2".to_owned()]);
    assert_eq!(notices(&task), [expected.clone(), expected]);
}

#[test]
fn records_the_notice_of_the_human_once_after_a_stop_at_any_file_operation() {
    let folder = draft_spec().with("verification.md", human_verification());
    let child = "actions::approval::tests::approves_in_a_child_process";
    let mut stopped = 0;
    for operation in 1.. {
        let task = fixture(folder.clone());
        if finishes_in_child(&task, child, operation) {
            break;
        }
        stopped += 1;
        if task.stage() == Stage::NeedsSpecApproval {
            // What a claim records may come between the stop and the second try.
            record(
                &task,
                Event::Claim {
                    action: ClaimAction::Acquire,
                    session: "other".to_owned(),
                    previous: None,
                },
            );
            record(
                &task,
                Event::Stage {
                    stage: "needs-spec-approval".to_owned(),
                    column: Board::Spec,
                    reason: None,
                },
            );
            approve(&task).unwrap();
        }
        let expected = [Some(vec!["AC-2".to_owned()])];
        assert_eq!(notices(&task), expected, "after {operation}");
    }
    assert!(stopped > 0);
}
