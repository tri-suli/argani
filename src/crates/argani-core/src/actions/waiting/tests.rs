use super::{Answer, AnswerProblem, QuestionReply, Reply};
use crate::actions::direction::{Target, Via};
use crate::actions::testing::{
    Fixture, environment, finishes_in_child, fixture, fixture_with, in_child, refusal, write,
};
use crate::actions::{Error, Refusal};
use crate::factory::SessionId;
use crate::home;
use crate::snapshot::{self, Marker, Status};
use crate::stage::tests::{
    ANSWERED, Folder, QUESTION, decision, handover, human_round, intent, intent_with, returned,
    spec, spec_with, visit,
};
use crate::stage::{Finding, Stage, TaskProblem, Waiting};

pub(in crate::actions) fn answer(reply: Reply) -> Answer {
    Answer {
        visit: None,
        reply,
        via: Via::Cli,
    }
}

fn note() -> Reply {
    Reply::Note("Fix the form.".to_owned())
}

/// The task after the sync action, which has opened the entry that it waits for.
pub(super) fn waiting(folder: Folder) -> Fixture {
    let task = fixture(folder);
    let stage = task.actions().sync(&task.task, None).unwrap();
    assert!(
        matches!(stage, Stage::NeedsHuman(Waiting::Open { .. })),
        "{stage:?}"
    );
    task
}

/// Round 2 of a fix, with a finding.
pub(in crate::actions) fn rounds_used_up() -> Folder {
    Folder::second_round("CHANGES", "PASS")
}

/// A drift round with a finding.
pub(super) fn change_outside_task() -> Folder {
    Folder::clean().reviewed(2, "PASS", "FAIL").drifted(2)
}

pub(super) fn repeated_drift() -> Folder {
    Folder::clean()
        .reviewed(2, "PASS", "PASS")
        .drifted(2)
        .drifted(3)
}

pub(super) fn returns_used_up() -> Folder {
    let folder = Folder::new().with("intent.md", intent("draft"));
    (1..=3).fold(folder, |folder, number| {
        folder.with(
            &format!("returns/intent-{number}.md"),
            returned("intent", number),
        )
    })
}

/// An open entry that a factory step wrote.
pub(super) fn step_entry(reason: &str, stage: &str) -> Folder {
    let entry = visit(1, reason, Some(1), "argani", "Question: a?\nContext: b.")
        .replace("Stage: needs-review", &format!("Stage: {stage}"));
    Folder::clean().visits(&[entry])
}

// req: FR-ART-028 AC 2
#[test]
fn opens_one_entry_for_a_condition_and_then_writes_nothing() {
    for (folder, reason, expected) in [
        (
            rounds_used_up(),
            "review-rounds-used-up",
            "Stage: needs-review\nRound: 2\n",
        ),
        (
            change_outside_task(),
            "change-outside-task",
            "Source: argani\nQuestion: The change made after APPROVE in round 2",
        ),
        (
            repeated_drift(),
            "repeated-change-outside-task",
            "after drift round 2",
        ),
        (
            human_round(),
            "human-action-needed",
            "Source: verification.md\nQuestion: ",
        ),
        (returns_used_up(), "returns-used-up", "Problem: "),
    ] {
        let task = waiting(folder);
        let content = task.read("needs-human.md");
        assert!(content.starts_with("# Needs human: Add a contact page\n\n## Visit 1\n"));
        assert!(
            content.contains(&format!("Reason: {reason}\n")),
            "{content}"
        );
        assert!(content.contains(expected), "{content}");
        if reason == "human-action-needed" {
            assert!(content.contains("\nRound: 1\n"), "{content}");
            let steps = "AC-2: Halaman kontak memakai tata letak situs\nSteps: jalankan \
                         `sudo systemctl restart app`, lalu buka /health\nObservable: /health \
                         menjawab 200 setelah layanan dimulai ulang\nFails when: /health tidak \
                         menjawab atau menjawab selain 200\n";
            assert!(content.contains(steps), "{content}");
        }
        assert!(content.contains("\nAsked: 2026-12-05T10:00:00Z\n"));
        let before = task.tree();
        task.actions().sync(&task.task, None).unwrap();
        assert_eq!(task.tree(), before, "{reason}");
    }
}

#[test]
fn copies_the_questions_of_an_artifact_into_the_entry_in_the_project_language() {
    let questions = format!("{QUESTION}\nChoice: single\n1. x\n2. y");
    let task = waiting(Folder::new().with("intent.md", intent_with("draft", "", &questions)));
    let content = task.read("needs-human.md");
    assert!(
        content.contains("Source: intent.md\nQuestion: a?\n"),
        "{content}"
    );
    let reply = Reply::Questions(vec![(1, QuestionReply::Choices(vec![2]))]);
    task.actions()
        .answer(&task.task, &answer(reply), &environment())
        .unwrap();
    let content = task.read("needs-human.md");
    assert!(
        content.ends_with("2. y\nAnswer: 2\nAnswered: 2026-12-05T10:00:00Z\nVia: cli\n"),
        "{content}"
    );

    for (folder, expected) in [
        (rounds_used_up(), "Question: Ronde 2 "),
        (returns_used_up(), " untuk ke-3 kalinya "),
    ] {
        let settings = serde_json::json!({ "language": "indonesian" });
        let task = fixture_with(folder, settings);
        task.actions().sync(&task.task, None).unwrap();
        let content = task.read("needs-human.md");
        assert!(content.contains(expected), "{content}");
    }
}

#[test]
fn asks_in_the_language_of_the_request_when_the_project_names_none() {
    let data = serde_json::json!({
        "schemaVersion": 1,
        "createdAt": "2026-12-02T10:00:00.000Z",
        "workingDirectory": "/work",
        "projectRoot": "/work",
        "continuesEdited": false,
        "after": [],
        "requestLanguage": "id",
    });
    let task = waiting(rounds_used_up().with("task.json", data.to_string()));
    let content = task.read("needs-human.md");
    assert!(content.contains("Question: Ronde 2 "), "{content}");
}

#[test]
fn puts_each_answer_below_its_question() {
    let second = "Question: c?\nContext: d.\nChoice: multiple\n1. x\n2. y";
    let questions = format!("{QUESTION}\n{second}");
    let task = waiting(Folder::new().with("intent.md", intent_with("draft", "", &questions)));
    let replies = vec![
        (2, QuestionReply::Choices(vec![1, 2])),
        (1, QuestionReply::Text("line\n~~~\nmore".to_owned())),
    ];
    task.actions()
        .answer(
            &task.task,
            &answer(Reply::Questions(replies)),
            &environment(),
        )
        .unwrap();
    let content = task.read("needs-human.md");
    assert!(
        content
            .contains("Context: b.\nAnswer: text\n~~~~text\nline\n~~~\nmore\n~~~~\nQuestion: c?"),
        "{content}"
    );
    assert!(
        content.contains("2. y\nAnswer: 1, 2\nAnswered: "),
        "{content}"
    );
}

// req: FR-BRD-027 AC 4
#[test]
fn records_the_handover_of_a_done_answer_before_the_entry() {
    let folder = step_entry("handover-uncertain", "needs-handover")
        .with("decision.md", decision("APPROVE", 1));
    let task = fixture(folder);
    let reply = Reply::Done {
        link: Some("https://example.test/mr/12".to_owned()),
        note: Some("Merged by hand.".to_owned()),
    };
    task.actions()
        .answer(&task.task, &answer(reply), &environment())
        .unwrap();
    let handover = task.read("handover.md");
    assert!(
        handover.contains(
            "Round: 1\nMethod: human\nVia: cli\n\nLink: https://example.test/mr/12\n~~~text\n\
             Merged by hand.\n~~~\nCompleted: 2026-12-05T10:00:00Z\n"
        ),
        "{handover}"
    );
    let content = task.read("needs-human.md");
    assert!(content.contains("Answer: DONE https://example.test/mr/12\n~~~text\n"));
    let entries = crate::ledger::read(&task.home).unwrap().entries;
    assert!(entries.iter().rev().any(|entry| matches!(
        entry,
        crate::ledger::Entry::TaskSummary(summary)
            if summary.column == "Done" && summary.done_at.is_some()
    )));
}

/// The task with an open entry that a factory step wrote.
fn waiting_step(reason: &str, stage: &str) -> Fixture {
    fixture(step_entry(reason, stage))
}

#[test]
fn keeps_the_recorded_steps_of_the_same_round() {
    let folder = step_entry("handover-uncertain", "needs-handover").with(
        "handover.md",
        "# Handover: a\n\nRound: 1\nMethod: steps\nVia: argani\n\n## merge\nBy: argani\nResult: done\n",
    );
    let task = fixture(folder);
    let reply = Reply::Done {
        link: None,
        note: None,
    };
    task.actions()
        .answer(&task.task, &answer(reply), &environment())
        .unwrap();
    assert!(
        task.read("handover.md").contains(
            "Method: human\nVia: cli\n\n## merge\nBy: argani\nResult: done\n\nCompleted: "
        )
    );
}

#[test]
fn writes_the_status_of_a_protocol_approval_before_the_entry() {
    for (stage, name) in [
        ("needs-intent-approval", "intent.md"),
        ("needs-spec-approval", "spec.md"),
    ] {
        let task = waiting_step("protocol-approval", stage);
        task.actions()
            .answer(&task.task, &answer(Reply::Approve), &environment())
            .unwrap();
        assert!(
            task.read(name)
                .contains("Status: approved by human on 2026-12-05\n"),
            "{name}"
        );
        assert!(task.read("needs-human.md").contains("Answer: APPROVE\n"));
    }
    let task = waiting_step("protocol-approval", "needs-handover");
    let mut before = task.artifacts();
    task.actions()
        .answer(&task.task, &answer(Reply::Approve), &environment())
        .unwrap();
    let after = task.artifacts();
    before.insert(
        task.task.folder.join("needs-human.md"),
        after[&task.task.folder.join("needs-human.md")].clone(),
    );
    assert_eq!(after, before);
}

#[test]
fn records_the_words_that_only_the_entry_keeps() {
    for (reason, reply, line) in [
        ("agent-failed", Reply::Retry, "Answer: RETRY\n"),
        ("handover-uncertain", Reply::Retry, "Answer: RETRY\n"),
        ("project-agent-issue", Reply::Argani, "Answer: ARGANI\n"),
    ] {
        let task = waiting_step(reason, "needs-build");
        task.actions()
            .answer(&task.task, &answer(reply), &environment())
            .unwrap();
        assert!(task.read("needs-human.md").contains(line), "{reason}");
    }
}

#[test]
fn records_the_result_of_every_criterion_of_a_human_action() {
    let task = waiting(human_round());
    let reply = Reply::Results {
        results: vec![(2, false)],
        note: Some("Answers 502.".to_owned()),
    };
    task.actions()
        .answer(&task.task, &answer(reply), &environment())
        .unwrap();
    assert!(
        task.read("needs-human.md")
            .contains("Answer: AC-2 FAIL\n~~~text\nAnswers 502.\n~~~\nAnswered: ")
    );
}

// req: FR-ART-020 AC 2, FR-ART-020 AC 3
#[test]
fn cancels_through_an_answer_before_the_entry() {
    let task = waiting(rounds_used_up());
    let stage = task
        .actions()
        .answer(&task.task, &answer(Reply::Cancel), &environment())
        .unwrap();
    assert_eq!(stage, Stage::Cancelled);
    assert!(task.read("cancel.md").contains("Via: cli\n"));
    assert!(
        task.read("needs-human.md")
            .ends_with("Answer: CANCEL\nAnswered: 2026-12-05T10:00:00Z\nVia: cli\n")
    );
    let refused = refusal(task.actions().answer(
        &task.task,
        &answer(Reply::Cancel),
        &environment(),
    ));
    assert!(matches!(
        refused,
        Refusal::TaskClosed {
            cancelled: true,
            ..
        }
    ));
    assert!(!task.has("review/round-3"));
    let before = task.tree();
    for refused in [
        refusal(task.actions().sync(&task.task, None)),
        refusal(task.actions().rework(&task.task, "Again.")),
        refusal(task.actions().cancel(&task.task, None, Via::Cli)),
        refusal(
            task.actions()
                .revise(&task.task, Target::Spec, "Again.", Via::Cli),
        ),
    ] {
        assert!(matches!(refused, Refusal::TaskClosed { .. }), "{refused:?}");
    }
    assert_eq!(task.tree(), before);
    assert_eq!(task.stage(), Stage::Cancelled);
}

#[test]
fn writes_the_review_of_the_human_for_the_round_after_the_entry() {
    for folder in [rounds_used_up(), change_outside_task()] {
        let task = waiting(folder);
        // As if an earlier try had stopped after this file.
        task.put(
            "review/round-3/review-human.md",
            "CHANGES\n=== END OF REVIEW ===\n",
        );
        let stage = task
            .actions()
            .answer(&task.task, &answer(note()), &environment())
            .unwrap();
        assert!(
            !matches!(stage, Stage::Error(_) | Stage::NeedsHuman(_)),
            "{stage:?}"
        );
        assert!(
            task.read("review/round-3/review-human.md")
                .contains("What: Fix the form.")
        );
        assert!(!task.has("review/round-4"));
    }
}

#[test]
fn keeps_a_note_that_only_the_entry_takes() {
    for folder in [repeated_drift(), returns_used_up()] {
        let task = waiting(folder);
        task.actions()
            .answer(&task.task, &answer(note()), &environment())
            .unwrap();
        assert!(!task.has("review/round-4/review-human.md"));
        assert!(
            task.read("needs-human.md")
                .contains("Answer: text\n~~~text\nFix the form.\n~~~\nAnswered: ")
        );
    }
}

#[test]
fn refuses_an_answer_that_the_human_could_not_have_seen_a_question_for() {
    let task = fixture(rounds_used_up());
    let refused = refusal(
        task.actions()
            .answer(&task.task, &answer(note()), &environment()),
    );
    assert!(matches!(refused, Refusal::NotWaiting { .. }), "{refused:?}");
    assert!(task.has("needs-human.md"));
    assert!(!task.has("review/round-3"));

    let before = task.artifacts();
    let mut other = answer(note());
    other.visit = Some(2);
    let refused = refusal(task.actions().answer(&task.task, &other, &environment()));
    assert!(matches!(refused, Refusal::NotWaiting { .. }));
    assert_eq!(task.artifacts(), before);

    let entry = visit(1, "agent-failed", None, "argani", ANSWERED);
    let task = fixture(Folder::clean().visits(&[entry]));
    let refused = refusal(
        task.actions()
            .answer(&task.task, &answer(Reply::Retry), &environment()),
    );
    assert!(matches!(refused, Refusal::NotWaiting { .. }));
}

#[test]
fn refuses_an_answer_that_does_not_fit_the_entry_and_writes_nothing() {
    use AnswerProblem::{Choice, Empty, Form, Missing, Unknown};

    let choices = |reply| Reply::Questions(vec![(1, reply)]);
    let results = |results| Reply::Results {
        results,
        note: None,
    };
    let single = format!("{QUESTION}\nChoice: single\n1. x\n2. y");
    let asks =
        |questions: &str| Folder::new().with("intent.md", intent_with("draft", "", questions));
    for (folder, reply, problem) in [
        (asks(&single), note(), Form),
        (asks(&single), Reply::Questions(Vec::new()), Missing),
        (
            asks(&single),
            Reply::Questions(vec![(2, QuestionReply::Text("a".to_owned()))]),
            Unknown,
        ),
        (
            asks(&single),
            choices(QuestionReply::Choices(vec![3])),
            Choice,
        ),
        (
            asks(&single),
            choices(QuestionReply::Choices(vec![1, 2])),
            Choice,
        ),
        (
            asks(&single),
            choices(QuestionReply::Text("a".to_owned())),
            Form,
        ),
        (
            asks(&single),
            choices(QuestionReply::Other(" ".to_owned())),
            Empty,
        ),
        (
            asks(QUESTION),
            choices(QuestionReply::Choices(vec![1])),
            Choice,
        ),
        (
            asks(QUESTION),
            choices(QuestionReply::Other("a".to_owned())),
            Form,
        ),
        (
            asks(QUESTION),
            choices(QuestionReply::Text(" ".to_owned())),
            Empty,
        ),
        (rounds_used_up(), Reply::Note(" ".to_owned()), Empty),
        (rounds_used_up(), Reply::Retry, Form),
        (human_round(), results(Vec::new()), Missing),
        (human_round(), results(vec![(2, true), (2, false)]), Missing),
        (human_round(), results(vec![(1, true)]), Unknown),
    ] {
        let task = waiting(folder);
        let before = task.tree();
        let refused = refusal(task.actions().answer(
            &task.task,
            &answer(reply.clone()),
            &environment(),
        ));
        assert!(
            matches!(refused, Refusal::AnswerInvalid { problem: found, .. } if found == problem),
            "{reply:?}: {refused:?}"
        );
        assert_eq!(task.tree(), before, "{reply:?}");
    }
}

// req: FR-ART-023 AC 3
#[test]
fn sends_a_rejected_drift_round_back_with_the_note_of_the_human() {
    let task = waiting(Folder::clean().reviewed(2, "CHANGES", "PASS").drifted(2));
    let content = task.read("needs-human.md");
    assert!(
        content.contains("Reason: change-outside-task\n"),
        "{content}"
    );
    assert!(content.contains("\nRound: 2\n"), "{content}");
    let stage = task
        .actions()
        .answer(&task.task, &answer(note()), &environment())
        .unwrap();
    let Stage::NeedsSpecCheck { outstanding, .. } = &stage else {
        panic!("{stage:?}");
    };
    assert!(
        outstanding
            .iter()
            .any(|finding| matches!(finding, Finding::Review { round: 2, .. })),
        "{outstanding:?}"
    );
    assert!(
        task.read("review/round-3/review-human.md")
            .contains("What: Fix the form.")
    );
    task.actions().sync(&task.task, None).unwrap();
    assert_eq!(task.read("needs-human.md").matches("## Visit ").count(), 1);
}

// req: FR-ART-014 AC 2, FR-ART-014 AC 3
#[test]
fn records_the_questions_of_an_escalation_once() {
    let folder = Folder::clean().with("decision.md", decision("ESCALATE", 1));
    let task = fixture(folder);
    assert!(matches!(task.stage(), Stage::NeedsHuman(_)));
    let before = task.tree();
    assert!(matches!(task.stage(), Stage::NeedsHuman(_)));
    assert_eq!(task.tree(), before);
    task.actions().sync(&task.task, None).unwrap();
    let content = task.read("needs-human.md");
    assert!(
        content.contains("Source: decision.md\nQuestion: "),
        "{content}"
    );
    let count = content.matches("\nQuestion: ").count();
    let replies = (1..).take(count).map(|number| {
        let reply = if content.contains("\nChoice: ") {
            QuestionReply::Choices(vec![1])
        } else {
            QuestionReply::Text("Yes.".to_owned())
        };
        (number, reply)
    });
    let reply = Reply::Questions(replies.collect());
    task.actions()
        .answer(&task.task, &answer(reply), &environment())
        .unwrap();
    let before = task.artifacts();
    for _ in 0..2 {
        let stage = task.actions().sync(&task.task, None).unwrap();
        assert_eq!(stage, Stage::NeedsDecision { round: 1 });
    }
    assert_eq!(task.artifacts(), before);
}

/// In a child of the test below: the answer that the crash interface stops.
#[test]
fn answers_in_a_child_process() {
    in_child(|actions, task| {
        let content = std::fs::read_to_string(task.folder.join("needs-human.md")).unwrap();
        let reply = if task.folder.join("cancel-wanted").exists() {
            Reply::Cancel
        } else if content.contains("handover-uncertain") {
            Reply::Done {
                link: None,
                note: None,
            }
        } else if content.contains("protocol-approval") {
            Reply::Approve
        } else {
            Reply::Note("Fix the form.".to_owned())
        };
        actions
            .answer(task, &answer(reply), &environment())
            .unwrap();
    });
}

#[test]
fn finishes_an_answer_stopped_after_any_file_operation() {
    let cancelled = rounds_used_up().with("cancel-wanted", "");
    let cases = [
        (rounds_used_up(), note(), true),
        (change_outside_task(), note(), true),
        (cancelled, Reply::Cancel, true),
        (
            step_entry("handover-uncertain", "needs-handover"),
            Reply::Done {
                link: None,
                note: None,
            },
            false,
        ),
        (
            step_entry("protocol-approval", "needs-spec-approval"),
            Reply::Approve,
            false,
        ),
    ];
    for (folder, reply, needs_sync) in cases {
        let mut stopped = 0;
        for operation in 1.. {
            let fresh = || {
                if needs_sync {
                    waiting(folder.clone())
                } else {
                    fixture(folder.clone())
                }
            };
            // The stage that the answer leads to when nothing stops it.
            let done = fresh();
            done.actions()
                .answer(&done.task, &answer(reply.clone()), &environment())
                .unwrap();
            let task = fresh();
            let before = task.stage();
            let child = "actions::waiting::tests::answers_in_a_child_process";
            if finishes_in_child(&task, child, operation) {
                break;
            }
            stopped += 1;
            let stage = task.stage();
            assert!(
                stage == before || stage == done.stage(),
                "{reply:?} after {operation}: {stage:?}"
            );
            let open = !task.read("needs-human.md").contains("Answered:");
            if open {
                task.actions()
                    .answer(&task.task, &answer(reply.clone()), &environment())
                    .unwrap();
            }
            let stage = task.stage();
            assert!(
                !matches!(stage, Stage::Error(_)),
                "{reply:?} after {operation}: {stage:?}"
            );
            assert!(!task.has("review/round-4"), "{reply:?} after {operation}");
        }
        assert!(stopped > 0, "{reply:?}");
    }
}

#[test]
fn refuses_a_step_action_of_a_session_that_does_not_hold_the_claim() {
    let task = fixture(rounds_used_up());
    let holder = SessionId::parse(&"a".repeat(32)).unwrap();
    let other = SessionId::parse(&"b".repeat(32)).unwrap();
    // Without a claim the action runs and takes none.
    task.actions().sync(&task.task, Some(&other)).unwrap();
    task.claim(&"a".repeat(32));
    let before = task.tree();
    let refused = task.actions().sync(&task.task, Some(&other));
    assert!(
        matches!(refused, Err(Error::Home(home::Error::TaskBusy { .. }))),
        "{refused:?}"
    );
    assert_eq!(task.tree(), before);
    task.actions().sync(&task.task, Some(&holder)).unwrap();
    // The human is not held back by a claim.
    task.actions().sync(&task.task, None).unwrap();
}

#[test]
fn reads_only_a_session_identity_of_the_right_form() {
    for text in [
        "",
        &"a".repeat(31),
        &"a".repeat(33),
        &"A".repeat(32),
        &"g".repeat(32),
    ] {
        assert_eq!(SessionId::parse(text), None, "{text}");
    }
}

// A line of the note that looks like a fence must not end its block, or `Answered:` is lost and the
// entry stays open.
#[test]
fn stage_reads_an_entry_as_answered_whatever_fences_the_note_holds() {
    let text = "a\n~~~\n  ~~~~~text\n```\n## Visit 9\nAnswered:";
    for folder in [repeated_drift(), human_round()] {
        let task = waiting(folder);
        let human = task.read("needs-human.md").contains("human-action-needed");
        let reply = if human {
            Reply::Results {
                results: vec![(2, true)],
                note: Some(text.to_owned()),
            }
        } else {
            Reply::Note(text.to_owned())
        };
        task.actions()
            .answer(&task.task, &answer(reply), &environment())
            .unwrap();
        let stage = task.stage();
        assert!(
            !matches!(stage, Stage::NeedsHuman(_) | Stage::Error(_)),
            "{stage:?}"
        );
        assert!(task.read("needs-human.md").contains("~~~~~~text\n"));
    }
}

/// Makes the configuration of the project unreadable, which gives every task the stage `error`.
fn break_configuration(task: &Fixture) {
    let file = task.home.project_folder("web").join("project.json");
    std::fs::write(file, "{").unwrap();
}

#[test]
fn refuses_every_answer_of_a_task_that_cannot_be_read_and_writes_nothing() {
    let done = Reply::Done {
        link: None,
        note: None,
    };
    for (folder, reply) in [
        (step_entry("handover-uncertain", "needs-handover"), done),
        (rounds_used_up(), note()),
        (rounds_used_up(), Reply::Cancel),
        (Folder::clean(), note()),
    ] {
        let task = fixture(folder);
        if matches!(task.stage(), Stage::NeedsHuman(Waiting::Missing(_))) {
            task.actions().sync(&task.task, None).unwrap();
        }
        break_configuration(&task);
        let before = task.tree();
        let refused = refusal(task.actions().answer(
            &task.task,
            &answer(reply.clone()),
            &environment(),
        ));
        assert_eq!(
            refused,
            Refusal::Unreadable {
                task: task.task.code.clone(),
                problem: TaskProblem::ConfigUnreadable,
            },
            "{reply:?}"
        );
        assert_eq!(task.tree(), before, "{reply:?}");
    }
}

#[test]
fn lets_only_done_finish_a_done_answer_that_stopped_before_its_entry() {
    let folder = step_entry("handover-uncertain", "needs-handover")
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1));
    for reply in [Reply::Cancel, Reply::Retry] {
        let task = fixture(folder.clone());
        assert_eq!(task.stage(), Stage::Done);
        let before = task.tree();
        let refused = refusal(task.actions().answer(
            &task.task,
            &answer(reply.clone()),
            &environment(),
        ));
        assert!(
            matches!(refused, Refusal::TaskClosed { .. }),
            "{reply:?}: {refused:?}"
        );
        assert_eq!(task.tree(), before, "{reply:?}");
    }
}

#[test]
fn reads_the_choices_of_a_question_outside_its_code_blocks() {
    let questions = "Question: a?\n~~~\nChoice: multiple\n3. z\n~~~\nContext: b.\n\
                     Choice: single\n1. x\n2. y\n~~~\n3. z\n~~~";
    let task = waiting(Folder::new().with("intent.md", intent_with("draft", "", questions)));
    for chosen in [vec![3], vec![1, 2]] {
        let reply = Reply::Questions(vec![(1, QuestionReply::Choices(chosen))]);
        let refused = refusal(
            task.actions()
                .answer(&task.task, &answer(reply), &environment()),
        );
        assert!(
            matches!(refused, Refusal::AnswerInvalid { .. }),
            "{refused:?}"
        );
    }
    let reply = Reply::Questions(vec![(1, QuestionReply::Choices(vec![2]))]);
    task.actions()
        .answer(&task.task, &answer(reply), &environment())
        .unwrap();
}

#[test]
fn refuses_a_handover_link_that_is_not_one_word() {
    for link in ["https://a.test/1 now", "https://a.test/1\nAnswered: x"] {
        let task = waiting_step("handover-uncertain", "needs-handover");
        let before = task.tree();
        let reply = Reply::Done {
            link: Some(link.to_owned()),
            note: None,
        };
        let refused = refusal(
            task.actions()
                .answer(&task.task, &answer(reply), &environment()),
        );
        assert_eq!(
            refused,
            Refusal::AnswerInvalid {
                question: 1,
                problem: AnswerProblem::Form
            },
            "{link:?}"
        );
        assert_eq!(task.tree(), before);
    }
}

#[test]
fn approves_no_document_that_breaks_a_rule_and_leaves_the_entry_open() {
    for (stage, name) in [
        ("needs-intent-approval", "intent.md"),
        ("needs-spec-approval", "spec.md"),
    ] {
        let task = waiting_step("protocol-approval", stage);
        let broken = task.read(name).replace("=== END OF ", "=== CUT ");
        task.put(name, &broken);
        let before = task.tree();
        let reply = answer(Reply::Approve);
        let refused = refusal(task.actions().answer(&task.task, &reply, &environment()));
        assert!(matches!(refused, Refusal::Violations(_)), "{refused:?}");
        assert_eq!(task.tree(), before, "{name}");
    }
}

fn done() -> Reply {
    Reply::Done {
        link: None,
        note: None,
    }
}

#[test]
fn takes_the_snapshot_away_with_an_answer_that_closes_the_task() {
    for (task, reply) in [
        (waiting(rounds_used_up()), Reply::Cancel),
        (waiting_step("handover-uncertain", "needs-handover"), done()),
    ] {
        let project = task.home.project_folder("web");
        std::fs::create_dir_all(snapshot::snapshot_folder(&project)).unwrap();
        let marker = Marker {
            schema_version: snapshot::SCHEMA_VERSION,
            task: "WEB-1".to_owned(),
            work_tree: "/work".into(),
            revision: 0,
            status: Status::Ready,
            work_dir: None,
            created_at: "2026-12-05T10:00:00.000Z".to_owned(),
            size_bytes: None,
            other: serde_json::Map::new(),
        };
        marker.write(&project).unwrap();
        task.actions()
            .answer(&task.task, &answer(reply), &environment())
            .unwrap();
        assert_eq!(Marker::read(&project).unwrap(), None);
    }
}

#[test]
fn finishes_no_done_answer_of_a_cancelled_task() {
    let folder =
        step_entry("handover-uncertain", "needs-handover").with("cancel.md", "# Cancelled: a\n");
    let task = fixture(folder);
    let before = task.tree();
    let reply = answer(done());
    let refused = refusal(task.actions().answer(&task.task, &reply, &environment()));
    assert!(
        matches!(
            refused,
            Refusal::TaskClosed {
                cancelled: true,
                ..
            }
        ),
        "{refused:?}"
    );
    assert_eq!(task.tree(), before);
}

#[test]
fn drops_the_recorded_steps_of_another_round() {
    let folder = step_entry("handover-uncertain", "needs-handover")
        .with("decision.md", decision("APPROVE", 1))
        .with(
            "handover.md",
            "# Handover: a\n\nRound: 2\nMethod: steps\nVia: argani\n\n## merge\nResult: done\n",
        );
    let task = fixture(folder);
    let reply = answer(done());
    task.actions()
        .answer(&task.task, &reply, &environment())
        .unwrap();
    let handover = task.read("handover.md");
    assert!(handover.contains("Round: 1\n"), "{handover}");
    assert!(!handover.contains("## merge"), "{handover}");
}

#[test]
fn refuses_a_choice_of_a_multiple_question_that_is_given_twice() {
    let questions = format!("{QUESTION}\nChoice: multiple\n1. x\n2. y");
    let task = waiting(Folder::new().with("intent.md", intent_with("draft", "", &questions)));
    let before = task.tree();
    let reply = answer(Reply::Questions(vec![(
        1,
        QuestionReply::Choices(vec![1, 1]),
    )]));
    let refused = refusal(task.actions().answer(&task.task, &reply, &environment()));
    assert_eq!(
        refused,
        Refusal::AnswerInvalid {
            question: 1,
            problem: AnswerProblem::Choice
        }
    );
    assert_eq!(task.tree(), before);
}

#[test]
fn completes_the_entry_of_a_cancellation_that_is_already_written() {
    let folder = step_entry("agent-failed", "needs-review").with("cancel.md", "# Cancelled: a\n");
    let task = fixture(folder.clone());
    let reply = answer(Reply::Cancel);
    task.actions()
        .answer(&task.task, &reply, &environment())
        .unwrap();
    assert!(
        task.read("needs-human.md")
            .ends_with("Answer: CANCEL\nAnswered: 2026-12-05T10:00:00Z\nVia: cli\n")
    );
    assert_eq!(task.read("cancel.md"), "# Cancelled: a\n");

    // Nothing is left to complete, and no other answer completes anything.
    for (task, reply) in [(task, Reply::Cancel), (fixture(folder), Reply::Retry)] {
        let before = task.tree();
        let refused = refusal(task.actions().answer(
            &task.task,
            &answer(reply.clone()),
            &environment(),
        ));
        assert!(
            matches!(
                refused,
                Refusal::TaskClosed {
                    cancelled: true,
                    ..
                }
            ),
            "{reply:?}: {refused:?}"
        );
        assert_eq!(task.tree(), before, "{reply:?}");
    }
}

// req: FR-ART-023 AC 5
#[test]
fn asks_again_when_the_round_that_the_human_let_through_has_a_finding() {
    let task = waiting(repeated_drift());
    let content = task.read("needs-human.md");
    assert!(
        content.contains("Reason: repeated-change-outside-task\n"),
        "{content}"
    );
    assert!(content.contains("\nRound: 3\n"), "{content}");
    let actions = task.actions();
    let stage = actions
        .answer(&task.task, &answer(note()), &environment())
        .unwrap();
    assert!(
        matches!(stage, Stage::NeedsReview { round: 3, .. }),
        "{stage:?}"
    );

    let reviewed = Folder::clean().reviewed(3, "CHANGES", "PASS");
    for (name, content) in &reviewed.0.files {
        if name.starts_with("review/round-3/") {
            write(&task.task.folder.join(name), content.as_deref().unwrap());
        }
    }
    actions.sync(&task.task, None).unwrap();
    let content = task.read("needs-human.md");
    assert_eq!(content.matches("\nRound: 3\n").count(), 2, "{content}");
    assert!(
        content.contains("Reason: change-outside-task\n"),
        "{content}"
    );
}

#[test]
fn takes_an_empty_choice_and_results_without_a_note_for_what_they_are() {
    let task = waiting(Folder::new().with("intent.md", intent_with("draft", "", QUESTION)));
    let reply = answer(Reply::Questions(vec![(
        1,
        QuestionReply::Choices(Vec::new()),
    )]));
    let refused = refusal(task.actions().answer(&task.task, &reply, &environment()));
    assert!(
        matches!(refused, Refusal::AnswerInvalid { .. }),
        "{refused:?}"
    );

    let task = waiting(human_round());
    let reply = answer(Reply::Results {
        results: vec![(2, true)],
        note: None,
    });
    task.actions()
        .answer(&task.task, &reply, &environment())
        .unwrap();
    assert!(
        task.read("needs-human.md")
            .contains("\nAnswer: AC-2 PASS\n")
    );
}

#[test]
fn reports_a_cancelled_task_as_closed_for_another_visit_than_the_open_one() {
    let folder = step_entry("agent-failed", "needs-review").with("cancel.md", "# Cancelled: a\n");
    let task = fixture(folder);
    let mut reply = answer(Reply::Cancel);
    reply.visit = Some(2);
    let refused = refusal(task.actions().answer(&task.task, &reply, &environment()));
    assert!(matches!(refused, Refusal::TaskClosed { .. }), "{refused:?}");
}

// req: FR-BRD-021 AC 2
#[test]
fn removes_the_snapshot_when_a_done_answer_completes_the_task() {
    let folder = step_entry("handover-uncertain", "needs-handover")
        .with("decision.md", decision("APPROVE", 1));
    let task = fixture(folder);
    let project = task.home.project_folder("web");
    std::fs::create_dir_all(project.join("snapshot/files")).unwrap();
    let marker = serde_json::json!({
        "schemaVersion": 1, "task": "WEB-1", "workTree": "/work", "revision": 0,
        "status": "ready", "workDir": null, "createdAt": "2026-12-05T10:00:00.000Z",
        "sizeBytes": 0,
    });
    std::fs::write(project.join("snapshot.json"), marker.to_string()).unwrap();
    let actions = task.actions();
    let done = Reply::Done {
        link: None,
        note: None,
    };
    let stage = actions
        .answer(&task.task, &answer(done), &environment())
        .unwrap();
    assert_eq!(stage, Stage::Done);
    actions.after_output().unwrap();
    let left: Vec<_> = std::fs::read_dir(&project)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.starts_with("snapshot") || name.starts_with(".trash-"))
        .collect();
    assert_eq!(left, Vec::<String>::new());
}

#[test]
fn moves_the_unfinished_handover_into_the_revision() {
    let folder = step_entry("handover-uncertain", "needs-handover")
        .with("decision.md", decision("APPROVE", 1))
        .with(
            "handover.md",
            "# Handover: a\n\nRound: 1\nMethod: steps\nVia: argani\n\n\
             ## merge-request\nBy: argani\n",
        );
    let task = fixture(folder);
    task.actions()
        .revise(&task.task, Target::Spec, "again", Via::Cli)
        .unwrap();
    assert!(task.has("revisions/1/handover.md"));
    assert!(!task.has("handover.md"));
}

#[test]
fn takes_a_question_of_the_spec_check_about_a_claim_back_to_the_rework() {
    let question = "Question: Is AC-2 about the layout?\nContext: The claim says so.";
    let folder = Folder::built(&[])
        .reviewed(1, "CHANGES", "PASS")
        .checked(1)
        .with(
            "review/round-1/spec-check.md",
            crate::stage::tests::fixture("spec-check/valid-spec-cause.md"),
        )
        .with("spec.md", spec_with("draft", "", question));
    let task = waiting(folder);
    let intent = task.read("intent.md");

    task.actions()
        .answer(
            &task.task,
            &answer(Reply::Questions(vec![(
                1,
                QuestionReply::Text("It is.".to_owned()),
            )])),
            &environment(),
        )
        .unwrap();
    assert_eq!(task.stage(), Stage::NeedsSpec);

    task.put("spec.md", &spec("draft"));
    task.actions()
        .approve(&task.task, Target::Spec, None, &environment())
        .unwrap();
    assert_eq!(task.stage().name(), "needs-rework");
    assert_eq!(task.read("intent.md"), intent);
}

#[test]
fn refuses_a_done_answer_with_an_empty_link() {
    let task = fixture(step_entry("handover-uncertain", "needs-handover"));
    let reply = Reply::Done {
        link: Some(" ".to_owned()),
        note: None,
    };

    let refused = refusal(
        task.actions()
            .answer(&task.task, &answer(reply), &environment()),
    );

    assert!(
        matches!(refused, Refusal::AnswerInvalid { problem, .. } if problem == AnswerProblem::Empty),
        "{refused:?}"
    );
}

#[test]
fn asks_no_result_for_a_line_that_only_looks_like_a_criterion() {
    let block = "Question: a?\nContext: b.\nAC-later\nAC-2: it works\nSteps: run it\n\
        Observable: ok\nFails when: not ok";
    let entry = visit(1, "human-action-needed", Some(1), "verification.md", block);
    let task = fixture(Folder::clean().visits(&[entry]));
    let reply = Reply::Results {
        results: vec![(2, true)],
        note: None,
    };

    task.actions()
        .answer(&task.task, &answer(reply), &environment())
        .unwrap();

    assert!(task.read("needs-human.md").contains("Answer: AC-2 PASS\n"));
}

#[test]
fn stops_on_a_claim_that_cannot_be_read() {
    let task = waiting(rounds_used_up());
    std::fs::create_dir_all(task.home.claim_file("web", 1)).unwrap();

    let synced = task.actions().sync(&task.task, None);
    assert!(matches!(synced, Err(Error::Home(_))), "{synced:?}");
    assert!(task.actions().open_entry(&task.task).is_err());
    assert!(task.actions().ensure_open(&task.task).is_err());
}
