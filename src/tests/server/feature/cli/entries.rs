//! When a task is recorded as waiting for the human, and what an answer does to it.

use super::cli_actions::*;
use super::cli_rounds::*;
use super::*;

/// A task whose round 2 is complete with findings.
fn second_round() -> Fixture {
    let fixture = task_fixture();
    built(&fixture, &[1]);
    reviewed(&fixture, 1, "CHANGES", "PASS");
    checked(&fixture, 1);
    reviewed(&fixture, 2, "CHANGES", "PASS");
    fixture
}

fn files_of_the_task(fixture: &Fixture) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut found = data(fixture);
    found.retain(|path, _| path.starts_with(fixture.task()));
    found
}

// req: FR-ART-016 AC 2
#[test]
fn records_one_entry_however_often_it_is_synced() {
    for concurrently in [false, true] {
        let fixture = second_round();
        let before = files_of_the_task(&fixture);
        assert_eq!(stage(&fixture), "needs-human");
        assert_eq!(files_of_the_task(&fixture), before);

        if concurrently {
            let start = || {
                fixture
                    .command(&["task", "sync", "WEB-12"])
                    .spawn()
                    .unwrap()
            };
            for child in [start(), start()] {
                assert!(child.wait_with_output().unwrap().status.success());
            }
        } else {
            sync(&fixture);
            sync(&fixture);
        }

        assert_eq!(entries(&fixture).len(), 1, "{concurrently}");
    }
}

/// Synced twice: waiting for the human.
fn used_up() -> Fixture {
    let fixture = second_round();
    sync(&fixture);
    sync(&fixture);
    fixture
}

/// The note opens round `round`: its file holds it, and the spec check comes first.
#[track_caller]
fn spec_check_of_round(fixture: &Fixture, round: u32, note: &str) {
    assert_eq!(stage(fixture), "needs-spec-check");
    let file = format!("review/round-{round}/review-human.md");
    assert!(read(fixture, &file).contains(note));
}

// req: FR-ART-012 AC 1, FR-ART-012 AC 2
#[test]
fn opens_round_3_only_on_a_note() {
    let fixture = used_up();
    assert_eq!(stage(&fixture), "needs-human");
    let found = entries(&fixture);
    assert_eq!(found.len(), 1);
    assert!(found[0].contains("\nRound: 2\n"), "{}", found[0]);
    assert!(!fixture.task().join("review/round-3").exists());

    answered(&fixture, "\"rapikan jarak\"");

    spec_check_of_round(&fixture, 3, "rapikan jarak");
}

// req: FR-ART-012 AC 4
#[test]
fn asks_again_after_a_round_of_the_human() {
    let fixture = used_up();
    answered(&fixture, "\"rapikan jarak\"");
    checked(&fixture, 3);
    put(&fixture, "build.md", &build("None", &[1, 3]));
    reviewed(&fixture, 3, "CHANGES", "PASS");

    sync(&fixture);
    sync(&fixture);

    assert_eq!(stage(&fixture), "needs-human");
    let found = entries(&fixture);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[1].contains("\nRound: 3\n"), "{}", found[1]);
    assert!(!fixture.task().join("review/round-4").exists());

    answered(&fixture, "\"sekali lagi\"");

    spec_check_of_round(&fixture, 4, "sekali lagi");
}

// req: FR-ART-010 AC 3
#[test]
fn asks_the_question_of_a_build_before_its_review() {
    for reworked in [false, true] {
        let fixture = task_fixture();
        built(&fixture, &[]);
        if reworked {
            reviewed(&fixture, 1, "CHANGES", "PASS");
            checked(&fixture, 1);
        }
        let rounds: &[u32] = if reworked { &[1] } else { &[] };
        put(&fixture, "build.md", &build(QUESTION, rounds));

        sync(&fixture);

        assert_eq!(stage(&fixture), "needs-human");
        let found = entries(&fixture);
        assert!(found[0].contains("Source: build.md"), "{found:?}");
        answered(&fixture, "biru");
        if reworked {
            assert_eq!(stage(&fixture), "needs-rework");
            continue;
        }
        assert_eq!(stage(&fixture), "needs-build");
        assert!(!fixture.task().join("review/round-1").exists());
        put(&fixture, "build.md", &build("None", &[]));
        assert_eq!(stage(&fixture), "needs-review");
    }
}

/// The intent drafted with `questions`, synced.
fn intent_asking(questions: &str) -> Fixture {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &asking(&intent(), questions));
    sync(&fixture);
    fixture
}

const TWO_CHOICES: &str = "Question: Alamat mana?\nContext: Ada dua.\nChoice: single\n1. a\n2. b";

// req: FR-ART-016 AC 3
#[test]
fn refuses_a_choice_that_was_not_offered() {
    let fixture = intent_asking(TWO_CHOICES);
    let before = data(&fixture);

    for words in ["3", "Q1: 9"] {
        let (exit, value) = answer(&fixture, words);
        assert_eq!((exit, key(&value)), (1, "answer-invalid"), "{value}");
        assert!(message(&value).contains(": choice."), "{value}");
    }
    assert_eq!(data(&fixture), before);
}

const THREE_QUESTIONS: &str = "Question: Alamat mana?\nContext: Ada dua.\nChoice: single\n\
1. a\n2. b\n\nQuestion: Bagian mana?\nContext: Ada tiga.\nChoice: multiple\n1. a\n2. b\n3. c\n\n\
Question: Warna apa?\nContext: Belum ada.";

// req: FR-ART-016 AC 5
#[test]
fn records_each_answer_under_its_question() {
    let fixture = intent_asking(THREE_QUESTIONS);
    let before = data(&fixture);
    for (words, question) in [
        ("Q1: 2 Q4: \"x\"", 4),
        ("Q1: 5 Q2: 1 Q3: \"x\"", 1),
        ("Q1: 2 Q2: 4 Q3: \"x\"", 2),
    ] {
        let (exit, value) = answer(&fixture, words);
        assert_eq!(
            (exit, key(&value)),
            (1, "answer-invalid"),
            "{words}: {value}"
        );
        let named = format!("pertanyaan {question}");
        assert!(
            message(&value).to_lowercase().contains(&named),
            "{words}: {value}"
        );
    }
    assert_eq!(data(&fixture), before);

    answered(&fixture, "Q1: 2 Q2: 1,3 Q3: \"pakai warna utama situs\"");

    let entry = entries(&fixture).remove(0);
    let blocks: Vec<&str> = entry.split("Question: ").skip(1).collect();
    assert!(blocks[0].contains("\nAnswer: 2\n"), "{entry}");
    assert!(blocks[1].contains("\nAnswer: 1, 3\n"), "{entry}");
    assert!(blocks[2].contains("\nAnswer: text\n"), "{entry}");
    assert!(blocks[2].contains("pakai warna utama situs"), "{entry}");

    let [bare, marked] = ["2", "Q1: 2"].map(|words| {
        let fixture = intent_asking(TWO_CHOICES);
        answered(&fixture, words);
        read(&fixture, "needs-human.md")
    });
    assert_eq!(bare, marked);
}

// req: FR-ART-016 AC 6
#[test]
fn does_not_ask_an_answered_question_again() {
    let fixture = intent_asking(QUESTION);
    answered(&fixture, "biru");
    let entry = read(&fixture, "needs-human.md");
    let rewritten = asking(&intent(), QUESTION).replace("Pengunjung", "Tamu");
    put(&fixture, "intent.md", &rewritten);

    sync(&fixture);

    assert_eq!(read(&fixture, "needs-human.md"), entry);
    assert_eq!(stage(&fixture), "needs-intake");
}

fn escalation(round: u32) -> String {
    fixture_file("decision/valid-escalate.md").replace("Round: 2", &format!("Round: {round}"))
}

// req: FR-ART-016 AC 10
#[test]
fn records_the_same_question_again_for_a_later_round() {
    let fixture = task_fixture();
    built(&fixture, &[1]);
    reviewed(&fixture, 1, "CHANGES", "PASS");
    checked(&fixture, 1);
    reviewed(&fixture, 2, "PASS", "PASS");
    put(&fixture, "decision.md", &escalation(2));
    sync(&fixture);
    answered(&fixture, "\"ya\"");
    reviewed(&fixture, 3, "PASS", "PASS");
    put(&fixture, "review/round-3/drift.md", "# Drift\n");
    put(&fixture, "decision.md", &escalation(3));

    sync(&fixture);

    assert_eq!(stage(&fixture), "needs-human", "{}", shown(&fixture));
    let found = entries(&fixture);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[1].contains("Source: decision.md"), "{}", found[1]);
    assert!(found[1].contains("\nRound: 3\n"), "{}", found[1]);

    // The same question of `build.md` in the rework of another round.
    let fixture = task_fixture();
    built(&fixture, &[]);
    reviewed(&fixture, 1, "CHANGES", "PASS");
    checked(&fixture, 1);
    put(&fixture, "build.md", &build(QUESTION, &[]));
    sync(&fixture);
    answered(&fixture, "biru");
    put(&fixture, "build.md", &build("None", &[1]));
    reviewed(&fixture, 2, "CHANGES", "PASS");
    sync(&fixture);
    answered(&fixture, "\"sekali lagi\"");
    checked(&fixture, 2);
    put(&fixture, "build.md", &build(QUESTION, &[1]));

    sync(&fixture);

    let found = entries(&fixture);
    assert_eq!(found.len(), 3, "{found:?}");
    assert!(found[2].contains("Source: build.md"), "{}", found[2]);
}

fn returned(title: &str, gate: &str, number: u32, criteria: u32) -> String {
    let problems: String = (1..=criteria)
        .map(|criterion| format!("- {gate}.md AC-{criterion} - Problem: vague Why: cannot plan\n"))
        .collect();
    format!(
        "# {title} return: a\n\nReturn: {number}\n\n## Problems\n{problems}\n\
         === END OF RETURN ===\n"
    )
}

// req: FR-ART-016 AC 11
#[test]
fn asks_the_human_after_the_third_return_and_takes_only_a_note() {
    let fixture = task_fixture();
    let draft = intent().replace("Status: draft", "Status: draft\nReturn: 2");
    put(&fixture, "intent.md", &draft);
    for number in 1..=3 {
        let content = returned("Intent", "intent", number, 2);
        put(&fixture, &format!("returns/intent-{number}.md"), &content);
    }

    sync(&fixture);
    sync(&fixture);

    let found = entries(&fixture);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("Source: returns/intent-3.md"),
        "{found:?}"
    );
    assert_eq!(found[0].matches("\nProblem: ").count(), 2, "{found:?}");
    let before = data(&fixture);
    let (exit, value) = answer(&fixture, "RETRY");
    assert_eq!((exit, key(&value)), (1, "answer-invalid"), "{value}");
    assert_eq!(data(&fixture), before);

    let mut kept = files_of_the_task(&fixture);
    answered(&fixture, "\"tulis ulang AC-1\"");
    let mut after = files_of_the_task(&fixture);
    for files in [&mut kept, &mut after] {
        files.retain(|path, _| {
            !path.ends_with("needs-human.md") && !path.ends_with("history.jsonl")
        });
    }
    assert_eq!(after, kept);
    assert_eq!(stage(&fixture), "needs-intent-fix");
}

// req: FR-ART-015 AC 4
#[test]
fn records_both_questions_once_the_second_has_its_context() {
    let fixture = task_fixture();
    let bad = format!("{TWO_CHOICES}\n\nQuestion: Warna apa?");
    put(&fixture, "intent.md", &asking(&intent(), &bad));

    let (exit, value) = fixture.json(&["check", "WEB-12", "intent.md"], "");

    let rule = &value["data"]["violations"][0]["rule"];
    assert_eq!((exit, rule), (1, &json!("question-invalid")), "{value}");
    assert!(
        message(&value).to_lowercase().contains("pertanyaan 2"),
        "{value}"
    );

    let good = format!("{bad}\nContext: Belum ada.");
    put(&fixture, "intent.md", &asking(&intent(), &good));
    sync(&fixture);
    assert_eq!(stage(&fixture), "needs-human");
    let found = entries(&fixture);
    assert_eq!(found.len(), 1);
    let first = found[0].find("Question: Alamat mana?").unwrap();
    assert!(
        first < found[0].find("Question: Warna apa?").unwrap(),
        "{found:?}"
    );
}

/// Round 1 whose `AC-2` waits for the action of the human.
fn human_round(verdict: &str) -> Fixture {
    let fixture = task_fixture();
    built(&fixture, &[]);
    let verification = fixture_file("verification/valid-human-action.md");
    put(&fixture, "verification.md", &verification);
    reviewed(&fixture, 1, verdict, "PASS");
    let acceptance = read(&fixture, "review/round-1/acceptance.md");
    let (first, _) = acceptance.split_once("## AC-2").unwrap();
    let without = format!("{first}=== END OF ACCEPTANCE ===\n");
    put(&fixture, "review/round-1/acceptance.md", &without);
    fs::remove_dir_all(fixture.task().join("review/round-1/evidence")).unwrap();
    fixture
}

// req: FR-ART-028 AC 3
#[test]
fn checks_the_findings_before_it_asks_for_the_action_of_the_human() {
    let fixture = human_round("CHANGES");

    sync(&fixture);

    assert_eq!(stage(&fixture), "needs-spec-check");
    assert!(entries(&fixture).is_empty());
}

// req: FR-ART-028 AC 4
#[test]
fn asks_for_every_action_of_the_human_in_one_entry() {
    let fixture = human_round("PASS");
    // `AC-1` becomes a human action as `AC-2` is.
    let verification = read(&fixture, "verification.md");
    let first = verification.find("### Verification").unwrap();
    let second = verification.find("## AC-2").unwrap();
    let method = verification.rfind("### Verification").unwrap();
    let end = verification.find("=== END OF VERIFICATION ===").unwrap();
    let both = format!(
        "{}{}{}",
        &verification[..first],
        &verification[method..end],
        &verification[second..]
    );
    put(&fixture, "verification.md", &both);
    let acceptance = read(&fixture, "review/round-1/acceptance.md");
    let (head, _) = acceptance.split_once("## AC-1").unwrap();
    let empty = format!("{head}=== END OF ACCEPTANCE ===\n");
    put(&fixture, "review/round-1/acceptance.md", &empty);

    sync(&fixture);

    let found = entries(&fixture);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].contains("\nAC-1:"), "{found:?}");
    assert!(found[0].contains("\nAC-2:"), "{found:?}");
    let before = data(&fixture);
    let (exit, value) = answer(&fixture, "AC-1 PASS");
    assert_eq!((exit, key(&value)), (1, "answer-invalid"), "{value}");
    assert_eq!(data(&fixture), before);
}

/// Round 1 with findings and a spec check that changed the verification; the spec is a draft again.
fn spec_changed(questions: &str) -> Fixture {
    let fixture = task_fixture();
    built(&fixture, &[]);
    reviewed(&fixture, 1, "CHANGES", "PASS");
    // No tool here takes screenshots, and an approval asks for one.
    let verification = read(&fixture, "verification.md").replace("quote, screenshot", "quote");
    put(&fixture, "verification.md", &verification);
    checked(&fixture, 1);
    let check = fixture_file("spec-check/valid-spec-cause.md");
    put(&fixture, "review/round-1/spec-check.md", &check);
    let old = read(&fixture, "verification.md").replace("npm test -- contact", "npm test");
    put(&fixture, "review/round-1/verification-before.md", &old);
    let spec = asking(&fixture_file("spec/valid-contact-page.md"), questions);
    put(&fixture, "spec.md", &spec);
    fixture
}

// req: FR-ART-029 AC 3
#[test]
fn has_a_changed_spec_approved_before_the_rework() {
    let fixture = spec_changed("None");
    assert_eq!(stage(&fixture), "needs-spec-approval");

    let (exit, value) = fixture.json(&["task", "approve", "WEB-12", "spec"], "");

    assert_eq!(exit, 0, "{value}");
    assert!(read(&fixture, "spec.md").contains("Status: approved by argani"));
    assert_eq!(stage(&fixture), "needs-rework");
}

// req: FR-ART-029 AC 6
#[test]
fn asks_the_question_of_a_spec_check_before_anything_else() {
    let fixture = spec_changed(QUESTION);
    let built = read(&fixture, "build.md");

    sync(&fixture);

    assert_eq!(stage(&fixture), "needs-human");
    let found = entries(&fixture);
    assert!(found[0].contains("Source: spec.md"), "{found:?}");
    assert_eq!(read(&fixture, "build.md"), built);
}

// req: FR-ART-030 AC 4
#[test]
fn asks_the_human_after_the_third_return_of_a_spec() {
    let fixture = task_fixture();
    specified(&fixture, true);
    let spec = read(&fixture, "spec.md").replace("\nDate:", "\nReturn: 2\nDate:");
    put(&fixture, "spec.md", &spec);
    for number in 1..=3 {
        let content = returned("Spec", "spec", number, 1);
        put(&fixture, &format!("returns/spec-{number}.md"), &content);
    }

    sync(&fixture);

    assert_eq!(stage(&fixture), "needs-human");
    let found = entries(&fixture);
    assert!(found[0].contains("Source: returns/spec-3.md"), "{found:?}");
    answered(&fixture, "\"perjelas AC-1\"");
    assert_eq!(stage(&fixture), "needs-spec-fix");
}

// req: FR-ART-028 AC 6
#[test]
fn asks_for_the_action_of_the_human_again_in_round_2() {
    let fixture = human_round("PASS");
    sync(&fixture);
    answered(&fixture, "AC-2 PASS");
    let finding =
        "CHANGES\n- [Important] a.html:1 - What: x Why: y Fix: z\n=== END OF REVIEW ===\n";
    put(&fixture, "review/round-1/review-code.md", finding);
    checked(&fixture, 1);
    put(&fixture, "build.md", &build("None", &[1]));
    reviewed(&fixture, 2, "PASS", "PASS");
    let acceptance = read(&fixture, "review/round-2/acceptance.md");
    let (first, _) = acceptance.split_once("## AC-2").unwrap();
    let without = format!("{first}=== END OF ACCEPTANCE ===\n");
    put(&fixture, "review/round-2/acceptance.md", &without);
    fs::remove_dir_all(fixture.task().join("review/round-2/evidence")).unwrap();

    sync(&fixture);

    let found = entries(&fixture);
    assert_eq!(found.len(), 2, "{found:?}");
    for part in ["Reason: human-action-needed", "\nRound: 2\n", "AC-2:"] {
        assert!(found[1].contains(part), "{}", found[1]);
    }
    assert!(!found[1].contains("\nAnswered:"), "{}", found[1]);
}
