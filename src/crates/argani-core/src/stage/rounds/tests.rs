//! Rules 4 and 8 to 16: the build, the review rounds, and the approval.

use crate::stage::tests::*;

// req: FR-ART-018 AC 1
#[test]
fn rule_4_is_done_once_the_approval_is_handed_over() {
    let approved = Folder::clean().with("decision.md", decision("APPROVE", 1));
    let done = approved.with("handover.md", handover(1));
    stage_is(&done, Stage::Done, Column::Done);
    // Before rule 5: an entry without an answer does not undo a handover.
    let open = done
        .clone()
        .visits(&[visit(1, "agent-failed", None, "argani", "")]);
    assert_eq!(open.stage(), Stage::Done);
    // Before rule 6: what an earlier stage would ask for no longer matters.
    assert_eq!(done.without("intent.md").stage(), Stage::Done);
}

// req: FR-ART-029 AC 1, FR-ART-029 AC 2, FR-ART-029 AC 12
#[test]
fn a_rework_starts_with_a_spec_check_and_ends_with_a_whole_build() {
    let changes = Folder::built(&[]).reviewed(1, "CHANGES", "PASS");
    stage_is(&changes, spec_check_of(1, &[]), Column::Build);
    let early = changes.clone().with("build.md", build(&[1]));
    assert_eq!(early.stage(), spec_check_of(1, &[]));
    let checked = changes.checked(1);
    assert_eq!(checked.stage(), Stage::NeedsRework { round: 1 });
    let cut = checked.with("build.md", build(&[1]).replace("=== END OF BUILD ===", ""));
    assert_eq!(cut.stage(), Stage::NeedsRework { round: 1 });
}

// req: FR-ART-018 AC 1, FR-ART-018 AC 4, FR-ART-018 AC 7
#[test]
fn the_third_round_is_only_opened_by_the_human_or_by_drift() {
    let second = |verdict| {
        Folder::built(&[1, 2])
            .reviewed(1, "PASS", "PASS")
            .noted(2)
            .checked(2)
            .reviewed(2, verdict, "PASS")
    };
    assert_eq!(second("CHANGES").stage(), round_problems(2, false));
    assert_eq!(second("PASS").stage(), Stage::NeedsDecision { round: 2 });
    let noted_only = Folder::built(&[]).reviewed(1, "PASS", "PASS").noted(2);
    assert_eq!(noted_only.stage(), spec_check_of(2, &[]));
    // An answered N-2 without a next round matches no rule.
    let answered = visit(1, "review-rounds-used-up", Some(2), "argani", ANSWERED);
    let stuck = second("CHANGES").visits(&[answered]);
    stage_is(
        &stuck,
        Stage::Error(TaskProblem::UnknownLayout),
        Column::NeedsHuman,
    );
}

// req: FR-ART-018 AC 8
#[test]
fn rule_8_keeps_the_spec_check_ahead_of_the_spec_rules() {
    let changes = Folder::built(&[]).reviewed(1, "CHANGES", "PASS");
    stage_is(&changes, spec_check_of(1, &[]), Column::Build);
    let draft = changes.clone().with("spec.md", spec("draft"));
    assert_eq!(draft.stage(), spec_check_of(1, &[]));
    // The spec check changed a method, so the acceptance of round 1 no longer passes.
    let changed = draft
        .with("review/round-1/spec-before.md", spec(APPROVED))
        .with("review/round-1/verification-before.md", verification())
        .with(
            "verification.md",
            verification().replace(
                "Method: command\nRun: npm test -- contact",
                "Method: agent-check\nCheck: the form sends\nEvidence: quote",
            ),
        );
    assert_eq!(changed.stage(), spec_check_of(1, &[]));
    // Without the copy, rule 10 would approve the half-made spec.
    let uncopied = changed.without("review/round-1/spec-before.md");
    assert_eq!(uncopied.stage(), Stage::NeedsSpecApproval);
}

// The commands of the verification are read, never looked up.
// req: FR-ART-008 AC 4
#[test]
fn derives_the_same_stage_without_the_programs_of_the_verification() {
    let output = std::process::Command::new(std::env::current_exe().unwrap_or_default())
        .args([
            "--exact",
            "stage::rounds::tests::rule_11_builds_until_the_result_is_ready",
        ])
        .env("PATH", "")
        .output()
        .unwrap_or_else(|error| panic!("{error}"));
    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("1 passed"), "{output:?}");
}

// req: FR-ART-018 AC 1
#[test]
fn rule_11_builds_until_the_result_is_ready() {
    let folder = Folder::spec_approved();
    stage_is(&folder, Stage::NeedsBuild, Column::Build);
    let unplanned = folder.with("build.md", build(&[]));
    assert_eq!(unplanned.stage(), Stage::NeedsBuild);
    let unbuilt = Folder::built(&[]).without("build.md");
    assert_eq!(unbuilt.stage(), Stage::NeedsBuild);
}

// req: FR-ART-018 AC 1
#[test]
fn rule_12_reworks_until_the_round_has_its_section() {
    let checked = Folder::built(&[]).reviewed(1, "CHANGES", "PASS").checked(1);
    stage_is(&checked, Stage::NeedsRework { round: 1 }, Column::Build);
    // A section of another round does not count.
    let other = checked.clone().with("build.md", build(&[2]));
    assert_eq!(other.stage(), Stage::NeedsRework { round: 1 });
    let cut = checked
        .clone()
        .with("build.md", build(&[1]).replace("=== END OF BUILD ===", ""));
    assert_eq!(cut.stage(), Stage::NeedsRework { round: 1 });
    let reworked = checked.with("build.md", build(&[1]));
    stage_is(&reworked, Stage::NeedsReview { round: 2 }, Column::Review);
}

// req: FR-ART-018 AC 1, FR-ART-023 AC 6
#[test]
fn rule_13_reviews_until_the_round_is_complete() {
    let built = Folder::built(&[]);
    stage_is(&built, Stage::NeedsReview { round: 1 }, Column::Review);
    let first = |folder: Folder| assert_eq!(folder.stage(), Stage::NeedsReview { round: 1 });
    first(built.clone().opened(1));
    first(Folder::clean().without("review/round-1/change.diff"));
    first(Folder::clean().without("review/round-1/checklists.md"));
    first(Folder::clean().without("review/round-1/review-code.md"));
    first(Folder::clean().with("review/round-1/review-code.md", "PASS\n"));
    first(Folder::clean().without("review/round-1/acceptance.md"));
    let drift = Folder::clean()
        .with("decision.md", decision("APPROVE", 1))
        .drifted(2);
    assert_eq!(drift.stage(), Stage::NeedsReview { round: 2 });
}

// req: FR-ART-018 AC 1, FR-ART-014 AC 4
#[test]
fn rule_14_decides_a_clean_round() {
    let clean = Folder::clean();
    stage_is(&clean, Stage::NeedsDecision { round: 1 }, Column::Approve);
    let whole = decision("APPROVE", 1);
    let cut_off = whole.replace("=== END OF DECISION ===\n", "");
    assert_ne!(cut_off, whole);
    let broken = clean.clone().with("decision.md", cut_off);
    assert_eq!(broken.stage(), Stage::NeedsDecision { round: 1 });
    let asked_path = "Question: Apakah perubahan migrations/001.sql disetujui?\n\
        Context: Berkas itu path terlindung. Jawaban selain CANCEL berarti disetujui.";
    let answered = clean
        .with("decision.md", decision("ESCALATE", 1))
        .visits(&[visit(
            1,
            "agent-question",
            Some(1),
            "decision.md",
            &asked(asked_path, true),
        )]);
    stage_is(
        &answered,
        Stage::NeedsDecision { round: 1 },
        Column::Approve,
    );
    // The approver decides again and approves, with the protected path now answered.
    let approved = answered.with("decision.md", decision("APPROVE", 1));
    stage_is(
        &approved,
        Stage::NeedsHandover { round: 1 },
        Column::Approve,
    );
}

// req: FR-ART-014 AC 1
#[test]
fn a_decision_of_an_older_round_is_stale() {
    let drift = Folder::clean()
        .with("decision.md", decision("APPROVE", 1))
        .reviewed(2, "PASS", "PASS")
        .drifted(2);
    assert_eq!(drift.stage(), Stage::NeedsDecision { round: 2 });
}

// req: FR-ART-018 AC 1, FR-ART-023 AC 7
#[test]
fn rule_15_hands_over_until_the_handover_is_complete() {
    let approved = Folder::second_round("PASS", "PASS").with("decision.md", decision("APPROVE", 2));
    let handover_due = Stage::NeedsHandover { round: 2 };
    stage_is(&approved, handover_due.clone(), Column::Approve);
    let stale = approved.clone().with("handover.md", handover(1));
    assert_eq!(stale.stage(), handover_due);
    let unfinished = approved.clone().with("handover.md", "Round: 2\n");
    assert_eq!(unfinished.stage(), handover_due);
    let done = approved.with("handover.md", handover(2));
    assert_eq!(done.stage(), Stage::Done);
}

// req: FR-ART-023 AC 4
#[test]
fn a_failed_criterion_of_a_drift_round_is_not_reworked_on_its_own() {
    let drift = Folder::clean().reviewed(2, "PASS", "FAIL").drifted(2);
    assert_eq!(drift.stage(), round_problems(2, true));
}

#[test]
fn a_spec_check_that_does_not_pass_is_still_to_be_made() {
    let checked = Folder::built(&[1])
        .reviewed(1, "CHANGES", "PASS")
        .checked(1);
    for folder in [
        checked.clone().with("review/round-1/spec-check.md", "x"),
        checked.clone().without("review/round-1/spec-before.md"),
        checked.without("review/round-1/verification-before.md"),
    ] {
        assert_eq!(folder.stage(), spec_check_of(1, &[]));
    }
}

// req: FR-ART-028 AC 6
#[test]
fn the_human_answer_of_a_round_is_not_used_in_the_next() {
    let answer = format!("Answer: AC-2 PASS\n~~~text\nfine\n~~~\n{ANSWERED}");
    let accepted = |folder: Folder, round, second| {
        folder
            .with(
                &format!("review/round-{round}/acceptance.md"),
                human_acceptance(round, second),
            )
            .without(&format!(
                "review/round-{round}/evidence/ac-2-halaman-kontak.png"
            ))
    };
    let folder = Folder::second_round("PASS", "PASS")
        .with("verification.md", human_verification())
        .visits(&[visit(
            1,
            "human-action-needed",
            Some(1),
            "verification.md",
            &answer,
        )]);
    let folder = accepted(folder, 1, Some((1, "PASS", "fine\n")));
    // The human is asked again for the new round.
    assert_eq!(
        accepted(folder.clone(), 2, None).stage(),
        missing(Condition::HumanAction {
            round: 2,
            criteria: vec![2],
        })
    );
    // An acceptance that copies the old answer does not pass.
    let copied = accepted(folder, 2, Some((1, "PASS", "fine\n")));
    assert_eq!(copied.stage(), Stage::NeedsReview { round: 2 });
}

// Rule 16 is covered by `the_third_round_is_only_opened_by_the_human_or_by_drift`.

/// Round 1 with the checklists `names`, a passing `code` review, and a clean acceptance.
fn listing(names: &[&str]) -> Folder {
    let list: String = names.iter().map(|name| format!("- {name}\n")).collect();
    Folder::clean().with(
        "review/round-1/checklists.md",
        format!("# Checklists: round 1\n{list}"),
    )
}

// req: FR-ART-011 AC 2
#[test]
fn one_review_with_changes_sends_a_complete_round_to_the_spec_check() {
    let folder =
        listing(&["code", "security"]).with("review/round-1/review-security.md", review("CHANGES"));
    assert_eq!(folder.stage(), spec_check_of(1, &[]));
}

// req: FR-ART-011 AC 4
#[test]
fn a_round_waits_for_the_review_of_every_checklist() {
    let waiting = listing(&["code", "compliance", "query"])
        .with("review/round-1/review-compliance.md", review("PASS"));
    assert_eq!(waiting.stage(), Stage::NeedsReview { round: 1 });
    let complete = waiting.with("review/round-1/review-query.md", review("PASS"));
    assert_eq!(complete.stage(), Stage::NeedsDecision { round: 1 });
}

// req: FR-ART-013 AC 8
#[test]
fn a_request_deviation_leaves_the_round_clean() {
    let noted = acceptance(1, "PASS");
    let (kept, section) = noted
        .split_once("## Request deviations")
        .unwrap_or_default();
    assert!(section.contains("\n- "), "{noted}");
    let plain = format!("{kept}=== END OF ACCEPTANCE ===\n");
    let without = Folder::clean().with("review/round-1/acceptance.md", plain);
    assert_eq!(Folder::clean().stage(), without.stage());
    assert_eq!(without.stage(), Stage::NeedsDecision { round: 1 });
}
