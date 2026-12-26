//! An answer that is stopped between two file operations.

use super::Reply;
use super::tests::*;
use crate::actions::testing::{Fixture, environment, finishes_in_child, fixture};
use crate::stage::tests::{Folder, QUESTION, human_round, intent_with};
use crate::stage::{Stage, Waiting};

const CHILD: &str = "actions::waiting::tests::answers_in_a_child_process";

fn open(task: &Fixture) -> bool {
    !task.read("needs-human.md").contains("\nAnswered:")
}

// req: FR-ART-012 AC 7, FR-ART-016 AC 7
#[test]
fn writes_the_cancellation_before_the_entry_for_every_kind_of_entry() {
    let asked = Folder::new().with("intent.md", intent_with("draft", "", QUESTION));
    // Whether the sync action opens the entry, or a factory step has written it.
    let cases = [
        (asked, true),
        (rounds_used_up(), true),
        (change_outside_task(), true),
        (repeated_drift(), true),
        (human_round(), true),
        (returns_used_up(), true),
        (step_entry("agent-failed", "needs-review"), false),
        (step_entry("project-agent-issue", "needs-review"), false),
        (step_entry("time-limit-above-maximum", "needs-build"), false),
        (step_entry("handover-uncertain", "needs-handover"), false),
        (
            step_entry("protocol-approval", "needs-spec-approval"),
            false,
        ),
    ];
    for (number, (folder, needs_sync)) in cases.into_iter().enumerate() {
        let folder = folder.with("cancel-wanted", "");
        let mut between = 0;
        for operation in 1.. {
            let task = match needs_sync {
                true => waiting(folder.clone()),
                false => fixture(folder.clone()),
            };
            let rounds = |task: &Fixture| (1..5).filter(|round| has_round(task, *round)).count();
            let before = rounds(&task);
            let finished = finishes_in_child(&task, CHILD, operation);
            let cancelled = task.has("cancel.md");
            assert!(open(&task) || cancelled, "{number} after {operation}");
            if cancelled {
                assert_eq!(task.stage(), Stage::Cancelled, "{number} after {operation}");
                between += usize::from(open(&task));
            }
            assert_eq!(rounds(&task), before, "{number} after {operation}");
            if finished {
                assert!(cancelled && !open(&task), "{number}");
                break;
            }
        }
        assert!(between > 0, "{number}");
    }
}

fn has_round(task: &Fixture, round: u32) -> bool {
    task.has(&format!("review/round-{round}"))
}

// req: FR-ART-012 AC 7
#[test]
fn takes_the_note_again_for_the_same_round_after_a_stop() {
    let second = answer(Reply::Note("Second note.".to_owned()));
    let mut between = 0;
    for operation in 1.. {
        let task = waiting(rounds_used_up());
        if finishes_in_child(&task, CHILD, operation) {
            break;
        }
        if !task.has("review/round-3/review-human.md") || !open(&task) {
            continue;
        }
        between += 1;
        let stage = task.stage();
        assert!(
            matches!(
                stage,
                Stage::NeedsHuman(Waiting::Open { round: Some(2), .. })
            ),
            "after {operation}: {stage:?}"
        );
        task.actions()
            .answer(&task.task, &second, &environment())
            .unwrap();
        let note = task.read("review/round-3/review-human.md");
        assert!(note.contains("Second note."), "{note}");
        assert!(!open(&task) && !has_round(&task, 4), "after {operation}");
    }
    assert!(between > 0);
}
