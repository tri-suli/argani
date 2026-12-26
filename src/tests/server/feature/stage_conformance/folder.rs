//! The builder of a real task folder for a model state (PRD-14 section 10.4.5). Free text is fixed,
//! so the same state always gives the same files.

use std::collections::BTreeMap;

use super::state::{
    Condition, Document, GATES, Gate, Handover, Round, RoundKind, RoundResult, State, Verdict, bit,
};

/// The files of a task folder, named relative to it, and the folders that hold no file.
#[derive(PartialEq, Eq, Hash)]
pub struct Folder {
    pub files: BTreeMap<String, Vec<u8>>,
    pub empty_folders: Vec<String>,
}

const INTENT: &str = include_str!("../../fixtures/intent/valid-contact-page.md");
const SPEC: &str = include_str!("../../fixtures/spec/valid-contact-page.md");
const VERIFICATION: &str =
    include_str!("../../fixtures/verification/valid-command-and-agent-check.md");
const VERIFICATION_WITH_HUMAN_ACTION: &str =
    include_str!("../../fixtures/verification/valid-human-action.md");
const PLAN: &str = include_str!("../../fixtures/plan/valid-contact-page.md");
const BUILD: &str = include_str!("../../fixtures/build/valid-contact-page.md");
const ACCEPTANCE: &str = include_str!("../../fixtures/acceptance/valid-command-and-agent-check.md");
const SPEC_CHECK: &str = include_str!("../../fixtures/spec-check/valid-implementation-cause.md");
const QUESTION: &str = "Question: a?\nContext: b.";
/// The claim of an `acceptance.md` that no longer fits its verification.
pub const OUTDATED_CLAIM: &str = "Claim: outdated";

fn gate_name(gate: Gate) -> &'static str {
    match gate {
        Gate::Intent => "intent",
        Gate::Spec => "spec",
    }
}

/// `intent.md` or `spec.md` from its fixture, which is a draft without a question.
fn document(fixture: &str, status: Document, asks: bool, return_line: u8) -> String {
    let mut line = match status {
        Document::Approved => "Status: approved by argani on 2026-12-04".to_owned(),
        _ => "Status: draft".to_owned(),
    };
    if return_line > 0 {
        line += &format!("\nReturn: {return_line}");
    }
    let mut content = fixture.replace("Status: draft", &line);
    if asks {
        content = content.replace(
            "## Questions for human\nNone",
            &format!("## Questions for human\n{QUESTION}"),
        );
    }
    content
}

fn build(state: &State) -> String {
    let head = BUILD
        .split("## Questions for human")
        .next()
        .unwrap_or_default();
    let questions = if state.build_has_question {
        QUESTION
    } else {
        "None"
    };
    let rework: String = (0..u16::BITS as usize)
        .filter(|round| state.rework_marks & bit(*round) != 0)
        .map(|round| format!("## Rework after round {round}\n- fixed\n\n"))
        .collect();
    format!("{head}## Questions for human\n{questions}\n\n{rework}=== END OF BUILD ===\n")
}

/// The `Reason:` of the entry of `condition`.
pub fn reason(state: &State, condition: Condition, number: u8) -> &'static str {
    let drift = usize::from(number)
        .checked_sub(1)
        .and_then(|index| state.rounds().get(index))
        .is_some_and(|round| round.kind == RoundKind::Drift);
    match condition {
        Condition::IntentQuestion
        | Condition::SpecQuestion
        | Condition::BuildQuestion
        | Condition::DecisionQuestion => "agent-question",
        Condition::BadRound if drift => "change-outside-task",
        Condition::BadRound => "review-rounds-used-up",
        Condition::SecondDrift => "repeated-change-outside-task",
        Condition::HumanAction => "human-action-needed",
        Condition::UncertainHandover => "handover-uncertain",
        Condition::ReturnsUsedUp(_) => "returns-used-up",
    }
}

/// The `Round:` of the entry, where it has one.
pub fn entry_round(condition: Condition, number: u8) -> Option<u8> {
    match condition {
        Condition::IntentQuestion | Condition::SpecQuestion | Condition::ReturnsUsedUp(_) => None,
        _ => Some(number),
    }
}

/// The `Source:` of the entry.
pub fn source(condition: Condition, number: u8) -> String {
    match condition {
        Condition::IntentQuestion => "intent.md".to_owned(),
        Condition::SpecQuestion => "spec.md".to_owned(),
        Condition::BuildQuestion => "build.md".to_owned(),
        Condition::DecisionQuestion => "decision.md".to_owned(),
        Condition::BadRound | Condition::SecondDrift => "argani".to_owned(),
        Condition::HumanAction => "verification.md".to_owned(),
        Condition::UncertainHandover => "handover.md".to_owned(),
        Condition::ReturnsUsedUp(gate) => {
            format!("returns/{}-{number}.md", gate_name(gate))
        }
    }
}

fn entries(state: &State) -> String {
    let mut content = "# Needs human: a\n".to_owned();
    for (visit, entry) in (1..).zip(state.entries()) {
        let (condition, number) = (entry.condition, entry.number);
        let reason = reason(state, condition, number);
        content += &format!("\n## Visit {visit}\nReason: {reason}\nStage: needs-review\n");
        if let Some(round) = entry_round(condition, number) {
            content += &format!("Round: {round}\n");
        }
        content += &format!(
            "Asked: 2026-12-03T10:15:00Z\nSource: {}\n",
            source(condition, number)
        );
        let (asked, answer) = match condition {
            Condition::HumanAction => (
                // The criteria of a human action are part of its question block.
                "Question: a?\nContext: b.\nAC-2: Halaman kontak memakai tata letak situs",
                "Answer: AC-2 PASS",
            ),
            Condition::UncertainHandover => (QUESTION, "Answer: RETRY"),
            _ => (QUESTION, "Answer: text\n~~~text\nyes\n~~~"),
        };
        content += &format!("{asked}\n");
        if !entry.open {
            let answer = if cancelled(state, visit) {
                "Answer: CANCEL"
            } else {
                answer
            };
            content += &format!("{answer}\nAnswered: 2026-12-03T11:00:00Z\nVia: cli\n");
        }
    }
    content
}

/// Whether the entry of `visit` was closed by `CANCEL`: the model cancels a task in no other way.
fn cancelled(state: &State, visit: usize) -> bool {
    state.cancelled && visit == state.entries().len()
}

/// The visit of the `human-action` entry of `round`, when the human has given its results.
pub fn human_answer(state: &State, round: usize) -> Option<usize> {
    (1..)
        .zip(state.entries())
        .find(|(_, entry)| {
            entry.condition == Condition::HumanAction
                && usize::from(entry.number) == round
                && !entry.open
        })
        .map(|(visit, _)| visit)
        .filter(|visit| !cancelled(state, *visit))
}

fn acceptance(state: &State, number: usize, round: Round, result: RoundResult) -> String {
    let passed = ACCEPTANCE.replace("Round: 1", &format!("Round: {number}"));
    let (first, second) = passed.split_once("## AC-2").unwrap_or_default();
    let mut first = first.to_owned();
    if result == RoundResult::FailedCriterion {
        first = first
            .replace("Result: PASS", "Result: FAIL")
            .replace("Exit code: 0", "Exit code: 1");
    }
    if round.acceptance_outdated {
        first = first.replace(
            "Claim: Formulir kontak mengirim pesan ke alamat proyek",
            OUTDATED_CLAIM,
        );
    }
    let second = match human_answer(state, number) {
        _ if !state.has_human_action_criterion => format!("## AC-2{second}"),
        // A human action has an entry only once the human has answered.
        None => "=== END OF ACCEPTANCE ===\n".to_owned(),
        Some(visit) => format!(
            "## AC-2\nClaim: Halaman kontak memakai tata letak situs\nResult: PASS\n\
             Evidence: human {visit}\n\n=== END OF ACCEPTANCE ===\n"
        ),
    };
    format!("{first}{second}")
}

fn round_files(state: &State, number: usize, round: Round, folder: &mut Folder) {
    let mut add = |name: &str, content: String| {
        folder.files.insert(
            format!("review/round-{number}/{name}"),
            content.into_bytes(),
        );
    };
    match round.kind {
        RoundKind::Human => add(
            "review-human.md",
            "CHANGES\n\n- [Important] What: redo it\n\n=== END OF REVIEW ===\n".to_owned(),
        ),
        RoundKind::Drift => add("drift.md", "# Drift\n".to_owned()),
        RoundKind::Automatic => {}
    }
    // A round that the human asked for has only the note until it is reviewed.
    if round.kind != RoundKind::Human || round.result.is_some() {
        add(
            "checklists.md",
            format!("# Checklists: round {number}\n- code\n"),
        );
        add("change.diff", "diff\n".to_owned());
    }
    if let Some(result) = round.result {
        let review = if result == RoundResult::Changes {
            "CHANGES\n- [Important] a.html:1 - What: x Why: y Fix: z\n=== END OF REVIEW ===\n"
        } else {
            "PASS\n=== END OF REVIEW ===\n"
        };
        add("review-code.md", review.to_owned());
        add("acceptance.md", acceptance(state, number, round, result));
    }
    if round.spec_copy_exists {
        add(
            "spec-before.md",
            document(SPEC, Document::Approved, false, 0),
        );
        add("verification-before.md", verification(state).to_owned());
    }
    if round.spec_check_passed {
        add(
            "spec-check.md",
            SPEC_CHECK.replace("Round: 1", &format!("Round: {number}")),
        );
    }
    if round.result.is_some() && !state.has_human_action_criterion {
        folder.files.insert(
            format!("review/round-{number}/evidence/ac-2-halaman-kontak.png"),
            b"\x89PNG\r\n\x1a\n.".to_vec(),
        );
    }
}

fn verification(state: &State) -> &'static str {
    if state.has_human_action_criterion {
        VERIFICATION_WITH_HUMAN_ACTION
    } else {
        VERIFICATION
    }
}

pub fn build_folder(state: &State) -> Folder {
    let mut folder = Folder {
        files: BTreeMap::new(),
        empty_folders: Vec::new(),
    };
    let mut add = |name: &str, content: String| {
        folder.files.insert(name.to_owned(), content.into_bytes());
    };
    add("request.md", "Add a contact page\n".to_owned());
    if state.intent != Document::Missing {
        let line = state.return_line(Gate::Intent);
        add(
            "intent.md",
            document(INTENT, state.intent, state.intent_has_question, line),
        );
    }
    if state.spec != Document::Missing {
        let line = state.return_line(Gate::Spec);
        add(
            "spec.md",
            document(SPEC, state.spec, state.spec_has_question, line),
        );
        add("verification.md", verification(state).to_owned());
    }
    for gate in GATES {
        let name = gate_name(gate);
        for number in 1..=state.returns(gate) {
            add(
                &format!("returns/{name}-{number}.md"),
                format!(
                    "# {} return: a\n\nReturn: {number}\n\n## Problems\n\
                     - {name}.md AC-1 - Problem: vague Why: cannot plan\n\n=== END OF RETURN ===\n",
                    if gate == Gate::Intent {
                        "Intent"
                    } else {
                        "Spec"
                    }
                ),
            );
        }
    }
    if state.build_ready {
        add("plan.md", PLAN.to_owned());
    }
    if state.build_ready || state.build_has_question {
        add("build.md", build(state));
    }
    if let Some((verdict, round)) = state.decision {
        let (word, questions) = match verdict {
            Verdict::Approve => ("APPROVE semua AC PASS", "None"),
            Verdict::Escalate => ("ESCALATE path terlindung", QUESTION),
        };
        add(
            "decision.md",
            format!(
                "{word}\nRound: {round}\n\n## Summary\nx\n\n## Questions for human\n{questions}\n\n\
                 === END OF DECISION ===\n"
            ),
        );
    }
    if !state.entries().is_empty() {
        add("needs-human.md", entries(state));
    }
    let handover =
        |round| format!("# Handover: a\n\nRound: {round}\nMethod: none\nVia: argani\n\n");
    match state.handover {
        Handover::Missing => {}
        Handover::Partial(round) | Handover::FromEarlierRevision(round) => {
            add("handover.md", handover(usize::from(round)));
        }
        Handover::Completed => add(
            "handover.md",
            handover(state.latest_round_number()) + "Completed: 2026-12-04T10:00:00Z\n",
        ),
    }
    if state.cancelled {
        add("cancel.md", "# Cancelled: a\n\nVia: cli\n".to_owned());
    }
    for (number, round) in (1..).zip(state.rounds()) {
        round_files(state, number, *round, &mut folder);
    }
    if state.empty_round_folder {
        folder
            .empty_folders
            .push(format!("review/round-{}", state.latest_round_number() + 1));
    }
    folder
}
