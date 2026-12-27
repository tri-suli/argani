//! Rule 5: the open entry and the conditions that have no entry yet.

use crate::stage::tests::*;

// req: FR-ART-018 AC 1
#[test]
fn rule_5_waits_at_an_entry_without_an_answer() {
    let folder = Folder::new().visits(&[visit(3, "agent-failed", None, "argani", "")]);
    let open = Stage::NeedsHuman(Waiting::Open {
        visit: 3,
        reason: "agent-failed".to_owned(),
        stage: "needs-review".to_owned(),
        round: None,
    });
    assert_eq!(open.reason(), Some("agent-failed"));
    stage_is(&folder, open, Column::NeedsHuman);
}

// req: FR-ART-018 AC 1
#[test]
fn rule_5_asks_the_questions_that_no_entry_holds() {
    let questions = |source, round, questions: &[&str]| {
        missing(Condition::Questions {
            source,
            round,
            questions: questions.iter().map(|text| (*text).to_owned()).collect(),
        })
    };
    let both = format!("{QUESTION}\n\n{SECOND_QUESTION}");
    let intent = Folder::new().with("intent.md", intent_with("draft", "", &both));
    stage_is(
        &intent,
        questions("intent.md", None, &[QUESTION, SECOND_QUESTION]),
        Column::NeedsHuman,
    );
    // Only what is not yet recorded is asked, with spaces collapsed.
    let first = visit(
        1,
        "agent-question",
        None,
        "intent.md",
        &asked("Question:   a?\nContext:  b.", true),
    );
    let recorded = intent.visits(&[first]);
    assert_eq!(
        recorded.stage(),
        questions("intent.md", None, &[SECOND_QUESTION])
    );

    let spec = Folder::intent_approved()
        .with("spec.md", spec_with("draft", "", QUESTION))
        .with("verification.md", verification());
    assert_eq!(spec.stage(), questions("spec.md", None, &[QUESTION]));
    // An approved document asks nothing any more.
    let approved = spec.with("spec.md", spec_with(APPROVED, "", QUESTION));
    assert_eq!(approved.stage(), Stage::NeedsBuild);
    let approved = Folder::new().with("intent.md", intent_with(APPROVED, "", QUESTION));
    assert_eq!(approved.stage(), Stage::NeedsSpec);

    let build = Folder::spec_approved()
        .with("plan.md", fixture("plan/valid-contact-page.md"))
        .with("build.md", build_with(QUESTION, &[]));
    assert_eq!(build.stage(), questions("build.md", Some(0), &[QUESTION]));
    // A build file that is cut off is written again before its questions count.
    let whole = build_with(QUESTION, &[]);
    let cut_off = whole.replace("=== END OF BUILD ===\n", "");
    assert_ne!(cut_off, whole);
    let unfinished = build.clone().with("build.md", cut_off);
    assert_eq!(unfinished.stage(), Stage::NeedsBuild);
    // The same text of another round is asked again.
    let other_round = visit(
        1,
        "agent-question",
        Some(1),
        "build.md",
        &asked(QUESTION, true),
    );
    let again = build.clone().visits(&[other_round]);
    assert_eq!(again.stage(), questions("build.md", Some(0), &[QUESTION]));
    let same_round = visit(
        1,
        "agent-question",
        Some(0),
        "build.md",
        &asked(QUESTION, true),
    );
    assert_eq!(build.visits(&[same_round]).stage(), Stage::NeedsBuild);

    let escalated = Folder::clean().with("decision.md", decision("ESCALATE", 1));
    let asked_path = "Question: Apakah perubahan migrations/001.sql disetujui?\n\
        Context: Berkas itu path terlindung. Jawaban selain CANCEL berarti disetujui.";
    stage_is(
        &escalated,
        questions("decision.md", Some(1), &[asked_path]),
        Column::NeedsHuman,
    );
}

#[test]
fn rule_5_asks_in_the_order_of_the_conditions() {
    // N-1 comes before N-2.
    let both = Folder::second_round("CHANGES", "PASS").with("build.md", build_with(QUESTION, &[1]));
    assert_eq!(both.stage().reason(), Some("agent-question"));
    // N-2 comes before N-3.
    let drifts = Folder::clean()
        .drifted(1)
        .reviewed(2, "CHANGES", "PASS")
        .drifted(2);
    assert_eq!(drifts.stage(), round_problems(2, true));
    // N-4 comes before N-6.
    let waiting = (1..=3).fold(human_round().without("spec.md"), |folder, number| {
        folder.with(
            &format!("returns/intent-{number}.md"),
            returned("intent", number),
        )
    });
    assert_eq!(waiting.stage().reason(), Some("human-action-needed"));
}

// req: FR-ART-012 AC 3, FR-ART-012 AC 5, FR-ART-018 AC 1
#[test]
fn rule_5_sends_findings_after_round_1_to_the_human() {
    let findings = Folder::second_round("CHANGES", "PASS");
    stage_is(&findings, round_problems(2, false), Column::NeedsHuman);
    let failed = Folder::second_round("PASS", "FAIL");
    assert_eq!(failed.stage(), round_problems(2, false));
    let drift = Folder::clean().reviewed(2, "PASS", "FAIL").drifted(2);
    assert_eq!(drift.stage(), round_problems(2, true));
    assert_eq!(drift.stage().reason(), Some("change-outside-task"));
    assert_eq!(findings.stage().reason(), Some("review-rounds-used-up"));
    // The spec check that opened round 2 changed the spec.
    let changed_spec = Folder::second_round("CHANGES", "PASS").with(
        "review/round-1/spec-check.md",
        fixture("spec-check/valid-spec-cause.md"),
    );
    assert_eq!(changed_spec.stage(), round_problems(2, false));
    // A human action answered with `FAIL` is a finding like any other.
    let answer = format!("Answer: AC-2 FAIL\n~~~text\nbroken\n~~~\n{ANSWERED}");
    let acted = Folder::second_round("PASS", "PASS")
        .with("verification.md", human_verification())
        .with("review/round-1/acceptance.md", human_acceptance(1, None))
        .without("review/round-1/evidence/ac-2-halaman-kontak.png")
        .with(
            "review/round-2/acceptance.md",
            human_acceptance(2, Some((1, "FAIL", "broken\n"))),
        )
        .without("review/round-2/evidence/ac-2-halaman-kontak.png")
        .visits(&[visit(
            1,
            "human-action-needed",
            Some(2),
            "verification.md",
            &answer,
        )]);
    assert_eq!(acted.stage(), round_problems(2, false));
}

#[test]
fn an_entry_of_another_reason_or_round_does_not_cover_a_condition() {
    let folder = Folder::second_round("CHANGES", "PASS");
    for entry in [
        visit(1, "change-outside-task", Some(2), "argani", ANSWERED),
        visit(1, "review-rounds-used-up", Some(3), "argani", ANSWERED),
    ] {
        let found = folder.clone().visits(&[entry]).stage();
        assert_eq!(found, round_problems(2, false));
    }
}

// req: FR-ART-018 AC 1
#[test]
fn rule_5_stops_before_a_second_drift_in_a_row() {
    let drifts = Folder::clean()
        .reviewed(2, "PASS", "PASS")
        .drifted(2)
        .drifted(3);
    stage_is(
        &drifts,
        missing(Condition::RepeatedDrift { round: 3 }),
        Column::NeedsHuman,
    );
    let answered = visit(
        1,
        "repeated-change-outside-task",
        Some(3),
        "argani",
        ANSWERED,
    );
    let reviewed = drifts.visits(&[answered]);
    assert_eq!(reviewed.stage(), Stage::NeedsReview { round: 3 });
    // Its findings are a condition of their own.
    let failed = reviewed.reviewed(3, "CHANGES", "PASS");
    assert_eq!(failed.stage(), round_problems(3, true));
}

// req: FR-ART-018 AC 1, FR-ART-028 AC 7
#[test]
fn rule_5_asks_for_the_human_action_of_a_round_without_findings() {
    let waiting = human_round();
    stage_is(
        &waiting,
        missing(Condition::HumanAction {
            round: 1,
            criteria: vec![2],
        }),
        Column::NeedsHuman,
    );
    let answer = format!("Answer: AC-2 PASS\n~~~text\nfine\n~~~\n{ANSWERED}");
    let answered = waiting.visits(&[visit(
        1,
        "human-action-needed",
        Some(1),
        "verification.md",
        &answer,
    )]);
    stage_is(&answered, Stage::NeedsReview { round: 1 }, Column::Review);
    let recorded = answered.with(
        "review/round-1/acceptance.md",
        human_acceptance(1, Some((1, "PASS", "fine\n"))),
    );
    assert_eq!(recorded.stage(), Stage::NeedsDecision { round: 1 });
    // A finding makes the round rework, not ask.
    let findings = human_round().with("review/round-1/review-code.md", review("CHANGES"));
    assert_eq!(findings.stage(), spec_check_of(1, &[]));
}

#[test]
fn describes_each_entry_that_a_condition_asks_for() {
    let questions = |source, round| Condition::Questions {
        source,
        round,
        questions: Vec::new(),
    };
    let returns = |gate| Condition::ReturnsUsedUp { gate, number: 3 };
    let drift = Condition::RepeatedDrift { round: 3 };
    let action = Condition::HumanAction {
        round: 1,
        criteria: vec![2],
    };
    for (condition, reason, round, source, stage) in [
        (
            questions("intent.md", None),
            "agent-question",
            None,
            "intent.md",
            "needs-intake",
        ),
        (
            questions("spec.md", None),
            "agent-question",
            None,
            "spec.md",
            "needs-spec",
        ),
        (
            questions("build.md", Some(0)),
            "agent-question",
            Some(0),
            "build.md",
            "needs-build",
        ),
        (
            questions("build.md", Some(1)),
            "agent-question",
            Some(1),
            "build.md",
            "needs-rework",
        ),
        (
            questions("decision.md", Some(1)),
            "agent-question",
            Some(1),
            "decision.md",
            "needs-decision",
        ),
        (
            drift,
            "repeated-change-outside-task",
            Some(3),
            "argani",
            "needs-review",
        ),
        (
            action,
            "human-action-needed",
            Some(1),
            "verification.md",
            "needs-review",
        ),
        (
            returns(Gate::Intent),
            "returns-used-up",
            None,
            "returns/intent-3.md",
            "needs-intent-fix",
        ),
        (
            returns(Gate::Spec),
            "returns-used-up",
            None,
            "returns/spec-3.md",
            "needs-spec-fix",
        ),
    ] {
        assert_eq!(condition.reason(), reason);
        assert_eq!(condition.round(), round);
        assert_eq!(condition.source(), source);
        assert_eq!(condition.pending_stage(), stage);
    }
}

#[test]
fn an_entry_of_another_source_covers_neither_a_question_nor_a_third_return() {
    let other = visit(1, "agent-question", None, "spec.md", &asked(QUESTION, true));
    let intent = Folder::new()
        .with("intent.md", intent_with("draft", "", QUESTION))
        .visits(&[other]);
    assert_eq!(intent.stage().reason(), Some("agent-question"));

    let other = visit(1, "returns-used-up", None, "returns/spec-3.md", ANSWERED);
    let third = (1..=3)
        .fold(Folder::intent_approved(), |folder, number| {
            folder.with(
                &format!("returns/intent-{number}.md"),
                returned("intent", number),
            )
        })
        .visits(&[other]);
    assert_eq!(third.stage().reason(), Some("returns-used-up"));
}

#[test]
fn the_answered_entry_of_a_drift_round_names_the_change_outside_the_task() {
    let entry = visit(1, "change-outside-task", Some(2), "argani", ANSWERED);
    let folder = Folder::clean()
        .reviewed(2, "PASS", "FAIL")
        .drifted(2)
        .visits(&[entry]);
    assert_ne!(folder.stage(), round_problems(2, true));
}

#[test]
fn the_code_of_a_question_is_part_of_it() {
    let shown = |code: &str| format!("{QUESTION}\n```\n{code}\n```");
    let entry = visit(
        1,
        "agent-question",
        None,
        "intent.md",
        &asked(&shown("old"), true),
    );
    let folder = |code| {
        Folder::new()
            .with("intent.md", intent_with("draft", "", &shown(code)))
            .visits(std::slice::from_ref(&entry))
    };
    assert_eq!(folder("old").stage(), Stage::NeedsIntake);
    assert_eq!(
        folder("new").stage(),
        missing(Condition::Questions {
            source: "intent.md",
            round: None,
            questions: vec![shown("new")],
        })
    );
}
