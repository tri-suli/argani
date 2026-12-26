//! One test per row of the stage table of FR-ART-018, and one per pair of rules whose order
//! decides.

use std::fs;
use std::path::Path;

use argani_messages::Language;

use super::{Column, Condition, Finding, Stage, TaskProblem, Waiting, derive};
use crate::checker::Gate;
use crate::home::{Project, TaskSnapshot, parse_project};

fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/server/fixtures")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

fn project_with(extra: &str) -> Project {
    let content = format!(
        r#"{{"schemaVersion":1,"name":"web","prefix":"WEB","paths":["/work/web"],
        "verifyCommand":"npm test"{extra}}}"#
    );
    parse_project(
        content.as_bytes(),
        "web",
        Path::new("/home/a/.argani"),
        false,
    )
    .unwrap_or_else(|error| panic!("{error:?}"))
}

fn intent_with(status: &str, head: &str, questions: &str) -> String {
    fixture("intent/valid-contact-page.md")
        .replace("Status: draft", &format!("Status: {status}{head}"))
        .replace(
            "## Questions for human\nNone",
            &format!("## Questions for human\n{questions}"),
        )
}

const APPROVED: &str = "approved by argani on 2026-12-04";
const QUESTION: &str = "Question: a?\nContext: b.";
const SECOND_QUESTION: &str = "Question: c?\nContext: d.";

fn intent(status: &str) -> String {
    intent_with(status, "", "None")
}

fn spec_with(status: &str, head: &str, questions: &str) -> String {
    fixture("spec/valid-contact-page.md")
        .replace("Status: draft", &format!("Status: {status}{head}"))
        .replace(
            "## Questions for human\nNone",
            &format!("## Questions for human\n{questions}"),
        )
}

fn spec(status: &str) -> String {
    spec_with(status, "", "None")
}

fn verification() -> String {
    fixture("verification/valid-command-and-agent-check.md")
}

fn human_verification() -> String {
    fixture("verification/valid-human-action.md")
}

fn build_with(questions: &str, reworked: &[u32]) -> String {
    let rework: String = reworked
        .iter()
        .map(|round| format!("## Rework after round {round}\n- fixed\n\n"))
        .collect();
    fixture("build/valid-contact-page.md")
        .replace(
            "## Rework after round 1\n- Label formulir ditambahkan\n\n",
            "",
        )
        .replace(
            "## Questions for human\nNone\n\n",
            &format!("## Questions for human\n{questions}\n\n{rework}"),
        )
}

fn build(reworked: &[u32]) -> String {
    build_with("None", reworked)
}

fn review(verdict: &str) -> String {
    let finding = match verdict {
        "PASS" => "",
        _ => "- [Important] a.html:1 - What: x Why: y Fix: z\n",
    };
    format!("{verdict}\n{finding}=== END OF REVIEW ===\n")
}

fn acceptance(round: u32, second: &str) -> String {
    let passed = fixture("acceptance/valid-command-and-agent-check.md")
        .replace("Round: 1", &format!("Round: {round}"));
    let (first, rest) = passed.split_once("## AC-2").unwrap_or_default();
    format!("{first}## AC-2{}", rest.replacen("PASS", second, 1))
}

/// The second criterion answered by the human, or not yet in the file.
fn human_acceptance(round: u32, second: Option<(u32, &str, &str)>) -> String {
    let passed = acceptance(round, "PASS");
    let (first, _) = passed.split_once("## AC-2").unwrap_or_default();
    let second = second.map_or_else(String::new, |(visit, result, note)| {
        format!(
            "## AC-2\nClaim: Halaman kontak memakai tata letak situs\nResult: {result}\n\
             Evidence: human {visit}\n~~~text\n{note}~~~\n\n"
        )
    });
    format!("{first}{second}=== END OF ACCEPTANCE ===\n")
}

fn decision(word: &str, round: u32) -> String {
    let name = match word {
        "APPROVE" => "decision/valid-approve.md",
        _ => "decision/valid-escalate.md",
    };
    fixture(name).replace("Round: 2", &format!("Round: {round}"))
}

fn spec_check(round: u32) -> String {
    fixture("spec-check/valid-implementation-cause.md")
        .replace("Round: 1", &format!("Round: {round}"))
}

fn returned(gate: &str, number: u32) -> String {
    let title = if gate == "intent" { "Intent" } else { "Spec" };
    format!(
        "# {title} return: a\n\nReturn: {number}\n\n## Problems\n\
         - {gate}.md AC-1 - Problem: vague Why: cannot plan\n\n=== END OF RETURN ===\n"
    )
}

fn handover(round: u32) -> String {
    format!(
        "# Handover: a\n\nRound: {round}\nMethod: none\nVia: argani\n\n\
         Completed: 2026-12-04T10:00:00Z\n"
    )
}

/// One entry of `needs-human.md`; `rest` is what follows `Source:`.
fn visit(number: u32, reason: &str, round: Option<u32>, source: &str, rest: &str) -> String {
    let round = round.map_or_else(String::new, |round| format!("Round: {round}\n"));
    format!(
        "## Visit {number}\nReason: {reason}\nStage: needs-review\n{round}\
         Asked: 2026-12-03T10:15:00Z\nSource: {source}\n{rest}\n"
    )
}

const ANSWERED: &str = "Answered: 2026-12-03T11:00:00Z\nVia: cli\n";

fn asked(questions: &str, answered: bool) -> String {
    let answers = if answered {
        format!("Answer: text\n~~~text\nyes\n~~~\n{ANSWERED}")
    } else {
        String::new()
    };
    format!("{questions}\n{answers}")
}

/// The folder of a task.
#[derive(Clone)]
struct Folder(TaskSnapshot);

impl Folder {
    fn new() -> Self {
        Self(TaskSnapshot::default()).with("request.md", "Add a contact page\n")
    }

    fn with(mut self, name: &str, content: impl Into<Vec<u8>>) -> Self {
        self.0.files.insert(name.to_owned(), Some(content.into()));
        self
    }

    fn without(mut self, name: &str) -> Self {
        self.0.files.remove(name);
        self
    }

    fn unreadable(mut self, name: &str) -> Self {
        self.0.files.insert(name.to_owned(), None);
        self
    }

    fn stage(&self) -> Stage {
        derive(Some(&self.0), Some(&project_with("")))
    }

    fn intent_approved() -> Self {
        Self::new().with("intent.md", intent(APPROVED))
    }

    fn spec_approved() -> Self {
        Self::intent_approved()
            .with("spec.md", spec(APPROVED))
            .with("verification.md", verification())
    }

    fn built(reworked: &[u32]) -> Self {
        Self::spec_approved()
            .with("plan.md", fixture("plan/valid-contact-page.md"))
            .with("build.md", build(reworked))
    }

    /// Opens round `round` with the checklist `code`.
    fn opened(self, round: u32) -> Self {
        let folder = format!("review/round-{round}");
        self.with(
            &format!("{folder}/checklists.md"),
            format!("# Checklists: round {round}\n- code\n"),
        )
        .with(&format!("{folder}/change.diff"), "diff\n")
    }

    /// Opens round `round` and fills in the review and the result of `AC-2`.
    fn reviewed(self, round: u32, verdict: &str, second: &str) -> Self {
        let folder = format!("review/round-{round}");
        self.opened(round)
            .with(&format!("{folder}/review-code.md"), review(verdict))
            .with(
                &format!("{folder}/acceptance.md"),
                acceptance(round, second),
            )
            .with(
                &format!("{folder}/evidence/ac-2-halaman-kontak.png"),
                b"\x89PNG\r\n\x1a\n.".to_vec(),
            )
    }

    fn checked(self, round: u32) -> Self {
        let folder = format!("review/round-{round}");
        let spec = self.text("spec.md");
        let verification = self.text("verification.md");
        self.with(&format!("{folder}/spec-before.md"), spec)
            .with(&format!("{folder}/verification-before.md"), verification)
            .with(&format!("{folder}/spec-check.md"), spec_check(round))
    }

    fn noted(self, round: u32) -> Self {
        self.with(
            &format!("review/round-{round}/review-human.md"),
            "CHANGES\n- [Important] What: redo it\n=== END OF REVIEW ===\n",
        )
    }

    fn drifted(self, round: u32) -> Self {
        self.with(&format!("review/round-{round}/drift.md"), "# Drift\n")
    }

    fn visits(self, entries: &[String]) -> Self {
        self.with(
            "needs-human.md",
            format!("# Needs human: a\n\n{}", entries.concat()),
        )
    }

    fn text(&self, name: &str) -> Vec<u8> {
        self.0
            .files
            .get(name)
            .cloned()
            .flatten()
            .unwrap_or_default()
    }

    /// Round 1 complete and clean.
    fn clean() -> Self {
        Self::built(&[]).reviewed(1, "PASS", "PASS")
    }

    /// Round 1 with a finding, reworked, and round 2 complete with `verdict` and `second`.
    fn second_round(verdict: &str, second: &str) -> Self {
        Self::built(&[1])
            .reviewed(1, "CHANGES", "PASS")
            .checked(1)
            .reviewed(2, verdict, second)
    }
}

fn missing(condition: Condition) -> Stage {
    Stage::NeedsHuman(Waiting::Missing(condition))
}

fn round_problems(round: u32, drift: bool) -> Stage {
    missing(Condition::RoundProblems { round, drift })
}

fn spec_check_of(round: u32, outstanding: &[Finding]) -> Stage {
    Stage::NeedsSpecCheck {
        round,
        outstanding: outstanding.to_vec(),
    }
}

fn finding(round: u32) -> Finding {
    Finding::Review {
        round,
        checklist: "code".to_owned(),
    }
}

#[track_caller]
fn stage_is(folder: &Folder, stage: Stage, column: Column) {
    let found = folder.stage();
    assert_eq!(found, stage);
    assert_eq!(found.column(), column, "{}", found.name());
}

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

// req: FR-ART-018 AC 1, FR-ART-014 AC 1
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

    let build = Folder::spec_approved()
        .with("plan.md", fixture("plan/valid-contact-page.md"))
        .with("build.md", build_with(QUESTION, &[]));
    assert_eq!(build.stage(), questions("build.md", Some(0), &[QUESTION]));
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

/// Round 1 complete and waiting for the action of the human.
fn human_round() -> Folder {
    Folder::built(&[])
        .with("verification.md", human_verification())
        .reviewed(1, "PASS", "PASS")
        .with("review/round-1/acceptance.md", human_acceptance(1, None))
        .without("review/round-1/evidence/ac-2-halaman-kontak.png")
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
fn the_third_return_waits_for_the_human() {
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
    let broken = clean.clone().with("decision.md", "APPROVE\n");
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

// Rule 16 is covered by `the_third_round_is_only_opened_by_the_human_or_by_drift`.

#[test]
fn a_spec_check_lists_the_findings_no_rework_has_handled() {
    // Round 1 found, the human reworked before the automatic rework ran.
    let early = Folder::built(&[])
        .reviewed(1, "CHANGES", "FAIL")
        .with("review/round-1/review-notes.txt", "not a review")
        .noted(2);
    let round_1 = [
        finding(1),
        Finding::Criterion {
            round: 1,
            criterion: 2,
        },
    ];
    assert_eq!(early.stage(), spec_check_of(2, &round_1));
    // A second note before the first is handled.
    let twice = early.noted(3);
    let mut three = round_1.to_vec();
    three.push(Finding::HumanNote { round: 2 });
    assert_eq!(twice.stage(), spec_check_of(3, &three));
    // The rework of round 3 handles them all.
    let handled = twice
        .checked(3)
        .with("build.md", build(&[3]))
        .reviewed(3, "CHANGES", "PASS")
        .noted(4);
    assert_eq!(handled.stage(), spec_check_of(4, &[finding(3)]));
}

#[test]
fn a_human_round_is_reviewed_after_its_rework_so_its_findings_need_a_later_one() {
    let folder = Folder::built(&[1, 3])
        .reviewed(1, "PASS", "PASS")
        .noted(2)
        .checked(2)
        .reviewed(2, "PASS", "FAIL")
        .noted(3)
        .checked(3)
        .with("build.md", build(&[2]));
    // The rework of round 2 took in its note but not what its reviewers found afterwards.
    let folder = folder.noted(4);
    assert_eq!(
        folder.stage(),
        spec_check_of(
            4,
            &[
                Finding::Criterion {
                    round: 2,
                    criterion: 2
                },
                Finding::HumanNote { round: 3 },
            ]
        )
    );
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

// req: NFR-ART-001, FR-ARC-003 AC 2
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
