//! Rules 6 to 10: the intent, the spec, and their returns.

use crate::stage::tests::*;

// req: FR-ART-030 AC 6
#[test]
fn a_spec_without_its_return_line_after_the_build_is_no_open_return() {
    let folder = Folder::built(&[])
        .reviewed(1, "CHANGES", "PASS")
        .with("returns/spec-1.md", returned("spec", 1))
        .with("spec.md", spec("draft"));
    assert_eq!(folder.stage(), spec_check_of(1, &[]));
    let checked = folder.checked(1);
    assert_eq!(checked.stage(), Stage::NeedsSpecApproval);
}

// req: FR-ART-018 AC 1
#[test]
fn rules_6_and_7_take_the_intent_to_its_approval() {
    stage_is(&Folder::new(), Stage::NeedsIntake, Column::Intake);
    let broken = Folder::new().with("intent.md", "# Intent\n");
    assert_eq!(broken.stage(), Stage::NeedsIntake);
    let draft = Folder::new().with("intent.md", intent("draft"));
    stage_is(&draft, Stage::NeedsIntentApproval, Column::Intake);
    let answered = Folder::new()
        .with("intent.md", intent_with("draft", "", QUESTION))
        .visits(&[visit(
            1,
            "agent-question",
            None,
            "intent.md",
            &asked(QUESTION, true),
        )]);
    assert_eq!(answered.stage(), Stage::NeedsIntake);
}

// req: FR-ART-018 AC 11, FR-ART-030 AC 1
#[test]
fn rules_6a_and_7_send_a_returned_intent_back_and_approve_the_repair() {
    let returned_once =
        Folder::intent_approved().with("returns/intent-1.md", returned("intent", 1));
    stage_is(
        &returned_once,
        Stage::NeedsIntentFix { number: 1 },
        Column::Intake,
    );
    let repaired = returned_once.with("intent.md", intent_with("draft", "\nReturn: 1", "None"));
    stage_is(&repaired, Stage::NeedsIntentApproval, Column::Intake);
}

#[test]
fn rule_6_comes_before_rule_6a() {
    let folder = Folder::new().with("returns/intent-1.md", returned("intent", 1));
    assert_eq!(folder.stage(), Stage::NeedsIntake);
}

#[test]
fn a_return_file_that_does_not_pass_is_not_counted() {
    let folder = Folder::intent_approved().with("returns/intent-1.md", "Return: 1\n");
    assert_eq!(folder.stage(), Stage::NeedsSpec);
}

// req: FR-ART-018 AC 11
#[test]
fn only_the_third_return_waits_for_the_human() {
    let second = Folder::new()
        .with("intent.md", intent_with(APPROVED, "\nReturn: 1", "None"))
        .with("returns/intent-1.md", returned("intent", 1))
        .with("returns/intent-2.md", returned("intent", 2));
    assert_eq!(second.stage(), Stage::NeedsIntentFix { number: 2 });
    let intent = intent_with(APPROVED, "\nReturn: 2", "None");
    let third = (1..=3).fold(Folder::new().with("intent.md", intent), |folder, number| {
        folder.with(
            &format!("returns/intent-{number}.md"),
            returned("intent", number),
        )
    });
    stage_is(
        &third,
        missing(Condition::ReturnsUsedUp {
            gate: Gate::Intent,
            number: 3,
        }),
        Column::NeedsHuman,
    );
    let entry = |rest: &str| visit(1, "returns-used-up", None, "returns/intent-3.md", rest);
    let open = third.clone().visits(&[entry("")]);
    assert_eq!(open.stage().name(), "needs-human");
    let answered = third.visits(&[entry(ANSWERED)]);
    assert_eq!(answered.stage(), Stage::NeedsIntentFix { number: 3 });
}

// req: FR-ART-018 AC 11
#[test]
fn rule_9a_holds_only_before_the_first_build() {
    let returned_once = Folder::spec_approved().with("returns/spec-1.md", returned("spec", 1));
    stage_is(
        &returned_once,
        Stage::NeedsSpecFix { number: 1 },
        Column::Spec,
    );
    let planned = returned_once
        .clone()
        .with("plan.md", fixture("plan/valid-contact-page.md"));
    assert_eq!(planned.stage(), Stage::NeedsBuild);
    let opened = returned_once
        .with("plan.md", "x")
        .with("build.md", build(&[]))
        .opened(1)
        .without("plan.md");
    assert_eq!(opened.stage(), Stage::NeedsReview { round: 1 });
}

// req: FR-ART-018 AC 1
#[test]
fn rules_9_and_10_take_the_spec_to_its_approval() {
    let folder = Folder::intent_approved();
    stage_is(&folder, Stage::NeedsSpec, Column::Spec);
    let alone = folder.clone().with("spec.md", spec("draft"));
    assert_eq!(alone.stage(), Stage::NeedsSpec);
    let draft = alone.with("verification.md", verification());
    stage_is(&draft, Stage::NeedsSpecApproval, Column::Spec);
    let answered = draft
        .with("spec.md", spec_with("draft", "", QUESTION))
        .visits(&[visit(
            1,
            "agent-question",
            None,
            "spec.md",
            &asked(QUESTION, true),
        )]);
    assert_eq!(answered.stage(), Stage::NeedsSpec);
}

// req: FR-ART-018 AC 3
#[test]
fn an_answered_question_of_the_spec_stays_in_the_spec_column() {
    let folder = Folder::intent_approved()
        .with("spec.md", spec_with("draft", "", QUESTION))
        .with("verification.md", verification());
    let open = folder.clone().visits(&[visit(
        1,
        "agent-question",
        None,
        "spec.md",
        &asked(QUESTION, false),
    )]);
    assert_eq!(open.stage().column(), Column::NeedsHuman);
    let answered = folder.visits(&[visit(
        1,
        "agent-question",
        None,
        "spec.md",
        &asked(QUESTION, true),
    )]);
    assert_eq!(answered.stage().column(), Column::Spec);
}

#[test]
fn the_configuration_adds_reasons_and_limits_only_to_drafts() {
    let reason = human_verification().replace("privileged-access", "lab-instrument");
    let folder = Folder::intent_approved()
        .with("spec.md", spec("draft"))
        .with("verification.md", reason);
    let added = r#","humanActionReasons":[{"name":"lab-instrument","description":"d"}]"#;
    let with = derive(Some(&folder.0), Some(&project_with(added)));
    assert_eq!(with, Stage::NeedsSpecApproval);
    assert_eq!(folder.stage(), Stage::NeedsSpec);
    let approved = folder.with("spec.md", spec(APPROVED));
    assert_eq!(approved.stage(), Stage::NeedsBuild);
    let draft = Folder::new().with("intent.md", intent("draft"));
    let low = derive(Some(&draft.0), Some(&project_with(r#","acLimit":1"#)));
    assert_eq!(low, Stage::NeedsIntake);
}

/// The stage part of FR-ART-018 AC 10.
#[test]
fn a_task_in_review_keeps_its_stage_when_the_limits_and_reasons_change() {
    let reason = human_verification().replace("privileged-access", "lab-instrument");
    let folder = Folder::built(&[]).with("verification.md", reason).opened(1);
    let added = r#","humanActionReasons":[{"name":"lab-instrument","description":"d"}]"#;
    let before = derive(Some(&folder.0), Some(&project_with(added)));
    assert_eq!(before, Stage::NeedsReview { round: 1 });
    let after = derive(Some(&folder.0), Some(&project_with(r#","acLimit":1"#)));
    assert_eq!(after, before);
    // A checklist that the round was not opened with: the complete round stays complete.
    let folder = Folder::built(&[]).reviewed(1, "PASS", "PASS");
    let before = folder.stage();
    assert_eq!(before.name(), "needs-decision");
    let after = derive(
        Some(&folder.0),
        Some(&project_with(r#","checklists":["ux"]"#)),
    );
    assert_eq!(after, before);
}

#[test]
fn rule_6a_does_not_hold_once_the_spec_exists() {
    let folder = Folder::spec_approved().with("returns/intent-1.md", returned("intent", 1));
    assert_eq!(folder.stage(), Stage::NeedsBuild);
}

#[test]
fn no_question_of_the_spec_is_asked_while_the_spec_check_is_made() {
    let folder = Folder::built(&[])
        .reviewed(1, "CHANGES", "PASS")
        .with("spec.md", spec_with("draft", "", QUESTION));
    assert_eq!(folder.stage(), spec_check_of(1, &[]));
}

// req: FR-ART-003 AC 1
#[test]
fn an_intent_cut_off_before_its_closing_line_is_neither_read_nor_approved() {
    for status in ["draft", APPROVED] {
        let cut = intent(status).replace("=== END OF INTENT ===", "");
        assert_ne!(cut, intent(status));
        let folder = Folder::new().with("intent.md", cut);
        assert_eq!(folder.stage(), Stage::NeedsIntake, "{status}");
    }
}

// req: FR-ART-005 AC 1
#[test]
fn an_intent_that_names_a_manual_check_does_not_reach_the_spec() {
    let manual = intent("draft").replace(
        "Halaman kontak memakai tata letak situs",
        "Total dibulatkan — verify: manual: Manusia membuka halaman",
    );
    let folder = Folder::new().with("intent.md", manual);
    assert_eq!(folder.stage(), Stage::NeedsIntake);
}

// req: FR-ART-027 AC 1, FR-ART-027 AC 2
#[test]
fn a_broken_verification_keeps_the_build_from_starting() {
    let lawful = Folder::intent_approved()
        .with("spec.md", spec("draft"))
        .with("verification.md", verification());
    assert_eq!(lawful.stage(), Stage::NeedsSpecApproval);
    let entry = verification();
    let (first, _) = entry.split_once("## AC-2").unwrap_or_default();
    let missing = format!("{first}=== END OF VERIFICATION ===\n");
    let manual = entry.replace("Method: command", "Method: Manual");
    for broken in [missing, manual] {
        let folder = lawful.clone().with("verification.md", broken);
        assert_eq!(folder.stage(), Stage::NeedsSpec);
    }
}
