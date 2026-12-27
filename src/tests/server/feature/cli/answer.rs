//! `task command` with `answer`: the grammar of PRD-04 10.7.3 and what a refusal says.

use super::cli_actions::*;
use super::cli_rounds::QUESTION;
use super::*;

const NOTE_REASONS: [&str; 4] = [
    "review-rounds-used-up",
    "change-outside-task",
    "repeated-change-outside-task",
    "returns-used-up",
];

/// A task with one open entry of `reason`, whose questions are `questions`.
pub(crate) fn waiting(reason: &str, questions: &str) -> Fixture {
    let fixture = task_fixture();
    // An open entry asks something, or the task cannot be read.
    let asked = if questions.contains("Question:") {
        ""
    } else {
        "Question: a?\n"
    };
    let entry = format!(
        "# Needs human: a\n\n## Visit 1\nReason: {reason}\nStage: needs-review\nRound: 2\n\
         Asked: 2026-03-01T09:00:00Z\nSource: verification.md\n{asked}{questions}\n\n"
    );
    put(&fixture, "needs-human.md", &entry);
    fixture
}

fn answer(fixture: &Fixture, text: &str) -> (i32, Value) {
    fixture.json(
        &["task", "command", "--from-skill"],
        &format!("answer WEB-12 {text}\n"),
    )
}

fn refused(fixture: &Fixture, text: &str) -> Value {
    let before = data(fixture);
    let (exit, value) = answer(fixture, text);
    assert_eq!(
        (exit, key(&value)),
        (1, "answer-invalid"),
        "{text}: {value}"
    );
    assert_eq!(data(fixture), before, "{text}");
    value
}

fn recorded(fixture: &Fixture, text: &str) -> String {
    let (exit, value) = answer(fixture, text);
    assert_eq!(
        (exit, key(&value)),
        (0, "answer-recorded"),
        "{text}: {value}"
    );
    read(fixture, "needs-human.md")
}

#[test]
fn takes_no_answer_word_and_no_wrong_marker_as_a_note() {
    for reason in NOTE_REASONS {
        let fixture = waiting(reason, "- problem");
        for text in [
            "RETRY",
            "ARGANI",
            "APPROVE",
            "ACCEPT",
            "LIMIT 2h",
            "DONE",
            "DONE https://example.test/1 \"by hand\"",
            "AC-4 PASS",
            "Q1: RETRY",
            "Q1: AC-4 PASS",
            "Q1: a Q1: b",
            "Q1: a Q2: b",
            "Q2: a",
            "Q1: two words",
        ] {
            refused(&fixture, text);
        }
    }
}

#[test]
fn takes_a_quoted_word_and_free_text_as_a_note() {
    for (text, note) in [
        ("\"RETRY\"", "RETRY"),
        ("Q1: \"two words\"", "two words"),
        ("Q1: short", "short"),
        (
            "DONE with the header, please",
            "DONE with the header, please",
        ),
        ("retry", "retry"),
    ] {
        let fixture = waiting("review-rounds-used-up", "- problem");
        let entry = recorded(&fixture, text);
        assert!(entry.contains(&format!("~~~text\n{note}\n~~~")), "{entry}");
    }
}

#[test]
fn takes_the_marker_of_the_first_question_for_every_reason() {
    for (reason, questions, text, line) in [
        ("agent-failed", "- x", "Q1: RETRY", "Answer: RETRY"),
        ("handover-uncertain", "- x", "Q1: DONE", "Answer: DONE"),
        (
            "human-action-needed",
            "Question: restart?\nAC-2: layout",
            "Q1: AC-2 PASS",
            "Answer: AC-2 PASS",
        ),
    ] {
        let fixture = waiting(reason, questions);
        for text in ["Q2: RETRY", "Q1: RETRY Q1: RETRY"] {
            refused(&fixture, text);
        }
        let entry = recorded(&fixture, text);
        assert!(entry.contains(line), "{entry}");
    }
}

#[test]
fn drops_no_text_before_the_first_marker_of_several_questions() {
    let fixture = waiting("agent-question", &format!("{QUESTION}\n{QUESTION}"));
    // The markers are seen: it is not told that an answer is missing.
    for (text, problem) in [("halo Q1: a Q2: b", "form"), ("halo", "missing")] {
        let said = messages(&refused(&fixture, text));
        assert!(said.contains("pertanyaan 1 "), "{text}: {said}");
        assert!(said.contains(&format!(": {problem}.")), "{text}: {said}");
    }
}

#[test]
fn names_the_problem_and_never_repeats_the_answer() {
    let fixture = waiting("review-rounds-used-up", "- problem");
    let long = format!("DONE \"{}\"", "secret ".repeat(100_000));
    for text in ["AC-4 PASS", "Q2: secret", &long] {
        let value = refused(&fixture, text);
        let said = messages(&value);
        assert!(!said.contains("secret") && !said.contains("AC-4"), "{said}");
        assert!(said.len() < 1000, "{}", said.len());
    }
}

#[test]
fn names_the_valid_forms_as_the_prd_writes_them() {
    for (reason, forms) in [
        ("review-rounds-used-up", "\"<catatan>\", CANCEL"),
        (
            "human-action-needed",
            "AC-<n> PASS|FAIL [AC-<n> PASS|FAIL ...] [\"<catatan>\"], CANCEL",
        ),
        (
            "handover-uncertain",
            "DONE [<tautan>] [\"<catatan>\"], RETRY, CANCEL",
        ),
        ("agent-failed", "RETRY, CANCEL"),
        ("project-agent-issue", "RETRY, ARGANI, CANCEL"),
        ("protocol-approval", "APPROVE, CANCEL"),
        ("time-limit-above-maximum", "ACCEPT, LIMIT <durasi>, CANCEL"),
    ] {
        let fixture = waiting(reason, "- x");
        let value = refused(&fixture, "Q9: x");
        let said = message(&value);
        assert!(said.ends_with(&format!(": {forms}.")), "{reason}: {said}");
    }
}

#[test]
fn names_the_forms_of_every_question_that_was_asked() {
    let questions = "Question: a?\nContext: b.\nChoice: single\n1. x\n2. y\n\n\
        Question: c?\nContext: d.\nChoice: multiple\n1. x\n2. y\n\n\
        Question: e?\nContext: f.";
    let fixture = waiting("agent-question", questions);

    let value = refused(&fixture, "Q1: 9 Q2: 1 Q3: a");

    let forms = "Q1: <n>, Q1: other \"<teks>\", Q2: <n>,<n>[,...], Q2: other \"<teks>\", \
        Q3: \"<teks>\", Q3: <satu-kata>, CANCEL.";
    assert!(message(&value).ends_with(forms), "{value}");
}

#[test]
fn cancels_the_task_that_an_answer_cancels() {
    let fixture = waiting("agent-failed", "- x");

    let (exit, value) = answer(&fixture, "CANCEL");

    assert_eq!((exit, key(&value)), (0, "task-cancelled"), "{value}");
    assert!(fixture.task().join("cancel.md").exists());
}

#[test]
fn says_that_a_cancelled_task_is_closed_whatever_the_answer() {
    let fixture = waiting("agent-failed", "- x");
    put(&fixture, "cancel.md", "# Cancelled: x\n");
    let before = data(&fixture);

    for text in ["MAYBE", "Q2: x", "RETRY"] {
        let (exit, value) = answer(&fixture, text);
        assert_eq!((exit, key(&value)), (1, "task-closed"), "{text}: {value}");
    }
    assert_eq!(data(&fixture), before);
}

/// The answer names the visit that it was written for, so that a newer entry does not take it.
#[test]
fn keeps_an_answer_of_another_visit_out_of_the_open_one() {
    let fixture = waiting("agent-failed", "- x");
    let before = data(&fixture);

    // An answer of another visit is not judged, valid or not.
    for text in ["V2 RETRY", "V2 MAYBE"] {
        let (exit, value) = answer(&fixture, text);
        assert_eq!((exit, key(&value)), (1, "task-not-waiting"), "{value}");
    }
    assert_eq!(data(&fixture), before);
    // `+1` is no number, so this names no visit and is no answer.
    refused(&fixture, "V+1 RETRY");
    assert!(recorded(&fixture, "V1 RETRY").contains("Answer: RETRY"));
}

/// The entry that was read is the one that is answered: a newer one is refused. The pipe stops the
/// call between the two, so that nothing depends on time.
#[test]
fn does_not_answer_an_entry_that_came_after_the_one_it_read() {
    let fixture = waiting("agent-failed", "- x");
    let file = fixture.task().join("task.json");
    let content = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    assert!(
        Command::new("mkfifo")
            .arg(&file)
            .status()
            .unwrap()
            .success()
    );
    let mut child = fixture
        .command(&["task", "command", "--from-skill"])
        .spawn()
        .unwrap();
    let input = b"answer WEB-12 RETRY\n";
    child.stdin.take().unwrap().write_all(input).unwrap();

    // Opens when the call reads the task data, which follows its reading of the entry.
    let mut pipe = fs::OpenOptions::new().write(true).open(&file).unwrap();
    let entry = read(&fixture, "needs-human.md");
    let next = format!(
        "{entry}Answered: 2026-03-01T09:30:00Z\nVia: office\n\n## Visit 2\nReason: agent-failed\n\
         Stage: needs-review\nAsked: 2026-03-01T09:45:00Z\nSource: verification.md\nQuestion: a?\n"
    );
    put(&fixture, "needs-human.md", &next);
    let replaced = fixture.root.join("task.json");
    fs::write(&replaced, &content).unwrap();
    fs::rename(&replaced, &file).unwrap();
    pipe.write_all(&content).unwrap();
    drop(pipe);

    let (exit, value) = line(&child.wait_with_output().unwrap());

    assert_eq!((exit, key(&value)), (1, "task-not-waiting"), "{value}");
    assert_eq!(read(&fixture, "needs-human.md"), next);
}

/// The text reaches the binary whole; the hook lets it through.
// req: FR-TEC-007 AC 22
#[test]
fn records_a_text_that_names_the_home_as_it_is() {
    let fixture = waiting("returns-used-up", "- problem");
    let text = "lihat ~/.argani/projects/web/tasks/12-x/spec.md";

    let entry = recorded(&fixture, text);

    assert!(entry.contains(&format!("~~~text\n{text}\n~~~")), "{entry}");
}

#[test]
fn refuses_a_finished_task_as_closed_whatever_the_answer_says() {
    let fixture = waiting("agent-failed", "- x");
    for (name, content) in [
        (
            "review/round-2/checklists.md",
            "# Checklists: round 2\n- code\n",
        ),
        (
            "review/round-1/checklists.md",
            "# Checklists: round 1\n- code\n",
        ),
        ("review/round-2/review-human.md", "CHANGES\n"),
        ("decision.md", &fixture_file("decision/valid-approve.md")),
        ("handover.md", "Round: 2\nCompleted: 2026-02-28T00:00:00Z\n"),
    ] {
        put(&fixture, name, content);
    }
    let decision = read(&fixture, "decision.md");
    assert!(
        decision.lines().any(|line| line == "Round: 2"),
        "{decision}"
    );

    for words in ["zz", "RETRY"] {
        let (exit, value) = answer(&fixture, words);
        assert_eq!((exit, key(&value)), (1, "task-closed"), "{words}: {value}");
    }
}

#[test]
fn takes_a_marker_that_does_not_start_a_single_answer_as_part_of_it() {
    let asked = [("agent-question", QUESTION)];
    let notes = NOTE_REASONS.map(|reason| (reason, "- problem"));
    for (reason, questions) in asked.into_iter().chain(notes) {
        for text in ["pakai jawaban Q2: lama", "fix it Q1: now"] {
            let fixture = waiting(reason, questions);
            let entry = recorded(&fixture, text);
            let kept = format!("~~~text\n{text}\n~~~");
            assert!(entry.contains(&kept), "{reason}: {entry}");
        }
    }
}

/// `script` in `sh`, with the binary as `$0`.
fn shell(fixture: &Fixture, script: &str) -> std::process::Output {
    std::process::Command::new("/bin/sh")
        .args(["-c", script, env!("CARGO_BIN_EXE_argani")])
        .env_clear()
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|path| ("LLVM_PROFILE_FILE", path)))
        .envs(
            fixture
                .environment
                .iter()
                .map(|(name, value)| (name, value)),
        )
        .current_dir(fixture.root.join("web"))
        .output()
        .unwrap()
}

/// The second case of FR-TEC-007 AC 5: the shell ends the text at the first marker line.
#[test]
fn receives_only_the_text_before_a_marker_line() {
    let fixture = waiting("returns-used-up", "- problem");
    let script = "\"$0\" task command --from-skill <<'ARGANI_TEXT'\nanswer WEB-12 satu\n\
                  ARGANI_TEXT\necho sisa\n";

    let output = shell(&fixture, script);

    let shown = String::from_utf8_lossy(&output.stdout);
    assert!(shown.contains("sisa"), "{shown}");
    let entry = read(&fixture, "needs-human.md");
    assert!(entry.contains("~~~text\nsatu\n~~~"), "{entry}");
}

#[test]
fn stops_at_an_open_entry_that_does_not_say_what_is_asked() {
    for entry in [
        "Reason:\nAsked: now\nQuestion: a?",
        "Asked: now\nQuestion: a?",
        "Reason: agent-failed\nAsked: now",
        "Reason: agent-failed\nQuestion:\nContext: b.",
    ] {
        let fixture = task_fixture();
        let content = format!("# Needs human: a\n\n## Visit 1\n{entry}\n");
        put(&fixture, "needs-human.md", &content);
        let before = data(&fixture);

        let (_, board) = fixture.json(&["board"], "");
        let task = &board["data"]["projects"][0]["tasks"][0];
        assert_eq!(task["stage"], "error", "{entry}: {board}");
        let shown = task.to_string();
        assert!(shown.contains("needs-human.md"), "{entry}: {shown}");
        for text in ["RETRY", "not an answer"] {
            let (exit, value) = answer(&fixture, text);
            assert_eq!(key(&value), "task-unreadable", "{entry} {exit}: {value}");
            assert!(message(&value).contains("needs-human.md"), "{value}");
        }
        assert_eq!(data(&fixture), before, "{entry}");
        // It can still be cancelled.
        let (_, value) = fixture.json(&["task", "command", "--from-skill"], "cancel WEB-12");
        assert_eq!(key(&value), "task-cancelled", "{entry}: {value}");
    }
}

#[test]
fn records_the_entry_of_a_condition_that_had_none_and_refuses_the_answer() {
    let fixture = task_fixture();
    let intent = fixture_file("intent/valid-three-questions.md");
    put(&fixture, "intent.md", &intent);

    let (exit, value) = answer(&fixture, "2");

    assert_eq!((exit, key(&value)), (1, "task-not-waiting"), "{value}");
    let entry = read(&fixture, "needs-human.md");
    assert!(entry.contains("## Visit 1\n"), "{entry}");
    assert!(!entry.contains("Answer"), "{entry}");
}

#[test]
fn records_one_cancellation_before_the_end_of_an_entry_with_two_questions() {
    let questions = "Question: a?\nContext: b.\n\nQuestion: c?\nContext: d.";
    let fixture = waiting("agent-question", questions);

    let (exit, value) = answer(&fixture, "CANCEL");

    assert_eq!((exit, key(&value)), (0, "task-cancelled"), "{value}");
    let entry = read(&fixture, "needs-human.md");
    assert_eq!(entry.matches("Answer:").count(), 1, "{entry}");
    let end = "Context: d.\nAnswer: CANCEL\nAnswered: ";
    assert!(entry.contains(end), "{entry}");
    assert!(fixture.task().join("cancel.md").exists());
}

/// The shell passes the text of the skill on; nothing of it runs.
#[test]
fn stores_texts_that_look_like_shell_code_exactly() {
    for text in [
        "pakai $(touch x-sentinel) saja",
        "pakai `touch x-sentinel` saja",
        "tanda \"kutip\" dan 'satu",
        "baris satu\nbaris dua",
        "garis\\miring \\n $HOME",
    ] {
        let fixture = waiting("returns-used-up", "- problem");
        let script = format!(
            "\"$0\" task command --from-skill <<'ARGANI_TEXT'\nanswer WEB-12 {text}\nARGANI_TEXT\n"
        );

        let output = shell(&fixture, &script);

        assert!(output.status.success(), "{text}: {output:?}");
        let entry = read(&fixture, "needs-human.md");
        let kept = format!("~~~text\n{text}\n~~~");
        assert!(entry.contains(&kept), "{text:?}: {entry}");
        assert!(!fixture.root.join("web/x-sentinel").exists(), "{text}");
    }
}

#[test]
fn takes_the_answer_to_a_question_that_starts_on_the_next_line() {
    let fixture = task_fixture();
    let intent = fixture_file("intent/valid-three-questions.md");
    let start = intent.find("Question: ").unwrap();
    let mut intent = intent[..start].to_owned();
    intent += "Question:\nWhich address does the form send to?\nContext: The request names none.\n\n\
               === END OF INTENT ===\n";
    put(&fixture, "intent.md", &intent);
    let (exit, value) = fixture.json(&["check", "WEB-12", "intent.md"], "");
    assert_eq!(exit, 0, "{value}");

    let (exit, value) = fixture.json(&["task", "sync", "WEB-12"], "");
    assert_eq!(exit, 0, "{value}");
    let (exit, value) = answer(&fixture, "a@example.com");

    assert_eq!((exit, key(&value)), (0, "answer-recorded"), "{value}");
}
