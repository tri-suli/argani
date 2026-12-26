//! One test per row of the stage table of FR-ART-018, and one per pair of rules whose order
//! decides.

pub(super) use std::fs;
pub(super) use std::path::Path;

pub(super) use argani_messages::Language;

pub(super) use super::{Column, Condition, Finding, Stage, TaskProblem, Waiting, derive};
pub(super) use crate::checker::Gate;
pub(super) use crate::home::{Project, TaskSnapshot, parse_project};

pub(super) fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/server/fixtures")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

pub(super) fn project_with(extra: &str) -> Project {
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

pub(super) fn intent_with(status: &str, head: &str, questions: &str) -> String {
    fixture("intent/valid-contact-page.md")
        .replace("Status: draft", &format!("Status: {status}{head}"))
        .replace(
            "## Questions for human\nNone",
            &format!("## Questions for human\n{questions}"),
        )
}

pub(super) const APPROVED: &str = "approved by argani on 2026-12-04";
pub(super) const QUESTION: &str = "Question: a?\nContext: b.";
pub(super) const SECOND_QUESTION: &str = "Question: c?\nContext: d.";

pub(super) fn intent(status: &str) -> String {
    intent_with(status, "", "None")
}

pub(super) fn spec_with(status: &str, head: &str, questions: &str) -> String {
    fixture("spec/valid-contact-page.md")
        .replace("Status: draft", &format!("Status: {status}{head}"))
        .replace(
            "## Questions for human\nNone",
            &format!("## Questions for human\n{questions}"),
        )
}

pub(super) fn spec(status: &str) -> String {
    spec_with(status, "", "None")
}

pub(super) fn verification() -> String {
    fixture("verification/valid-command-and-agent-check.md")
}

pub(super) fn human_verification() -> String {
    fixture("verification/valid-human-action.md")
}

pub(super) fn build_with(questions: &str, reworked: &[u32]) -> String {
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

pub(super) fn build(reworked: &[u32]) -> String {
    build_with("None", reworked)
}

pub(super) fn review(verdict: &str) -> String {
    let finding = match verdict {
        "PASS" => "",
        _ => "- [Important] a.html:1 - What: x Why: y Fix: z\n",
    };
    format!("{verdict}\n{finding}=== END OF REVIEW ===\n")
}

pub(super) fn acceptance(round: u32, second: &str) -> String {
    let passed = fixture("acceptance/valid-command-and-agent-check.md")
        .replace("Round: 1", &format!("Round: {round}"));
    let (first, rest) = passed.split_once("## AC-2").unwrap_or_default();
    format!("{first}## AC-2{}", rest.replacen("PASS", second, 1))
}

/// The second criterion answered by the human, or not yet in the file.
pub(super) fn human_acceptance(round: u32, second: Option<(u32, &str, &str)>) -> String {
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

pub(super) fn decision(word: &str, round: u32) -> String {
    let name = match word {
        "APPROVE" => "decision/valid-approve.md",
        _ => "decision/valid-escalate.md",
    };
    fixture(name).replace("Round: 2", &format!("Round: {round}"))
}

pub(super) fn spec_check(round: u32) -> String {
    fixture("spec-check/valid-implementation-cause.md")
        .replace("Round: 1", &format!("Round: {round}"))
}

pub(super) fn returned(gate: &str, number: u32) -> String {
    let title = if gate == "intent" { "Intent" } else { "Spec" };
    format!(
        "# {title} return: a\n\nReturn: {number}\n\n## Problems\n\
         - {gate}.md AC-1 - Problem: vague Why: cannot plan\n\n=== END OF RETURN ===\n"
    )
}

pub(super) fn handover(round: u32) -> String {
    format!(
        "# Handover: a\n\nRound: {round}\nMethod: none\nVia: argani\n\n\
         Completed: 2026-12-04T10:00:00Z\n"
    )
}

/// One entry of `needs-human.md`; `rest` is what follows `Source:`.
pub(super) fn visit(
    number: u32,
    reason: &str,
    round: Option<u32>,
    source: &str,
    rest: &str,
) -> String {
    let round = round.map_or_else(String::new, |round| format!("Round: {round}\n"));
    format!(
        "## Visit {number}\nReason: {reason}\nStage: needs-review\n{round}\
         Asked: 2026-12-03T10:15:00Z\nSource: {source}\n{rest}\n"
    )
}

pub(super) const ANSWERED: &str = "Answered: 2026-12-03T11:00:00Z\nVia: cli\n";

pub(super) fn asked(questions: &str, answered: bool) -> String {
    let answers = if answered {
        format!("Answer: text\n~~~text\nyes\n~~~\n{ANSWERED}")
    } else {
        String::new()
    };
    format!("{questions}\n{answers}")
}

/// The folder of a task.
#[derive(Clone)]
pub(super) struct Folder(pub(super) TaskSnapshot);

impl Folder {
    pub(super) fn new() -> Self {
        Self(TaskSnapshot::default()).with("request.md", "Add a contact page\n")
    }

    pub(super) fn with(mut self, name: &str, content: impl Into<Vec<u8>>) -> Self {
        self.0.files.insert(name.to_owned(), Some(content.into()));
        self
    }

    pub(super) fn without(mut self, name: &str) -> Self {
        self.0.files.remove(name);
        self
    }

    pub(super) fn unreadable(mut self, name: &str) -> Self {
        self.0.files.insert(name.to_owned(), None);
        self
    }

    pub(super) fn stage(&self) -> Stage {
        derive(Some(&self.0), Some(&project_with("")))
    }

    pub(super) fn intent_approved() -> Self {
        Self::new().with("intent.md", intent(APPROVED))
    }

    pub(super) fn spec_approved() -> Self {
        Self::intent_approved()
            .with("spec.md", spec(APPROVED))
            .with("verification.md", verification())
    }

    pub(super) fn built(reworked: &[u32]) -> Self {
        Self::spec_approved()
            .with("plan.md", fixture("plan/valid-contact-page.md"))
            .with("build.md", build(reworked))
    }

    /// Opens round `round` with the checklist `code`.
    pub(super) fn opened(self, round: u32) -> Self {
        let folder = format!("review/round-{round}");
        self.with(
            &format!("{folder}/checklists.md"),
            format!("# Checklists: round {round}\n- code\n"),
        )
        .with(&format!("{folder}/change.diff"), "diff\n")
    }

    /// Opens round `round` and fills in the review and the result of `AC-2`.
    pub(super) fn reviewed(self, round: u32, verdict: &str, second: &str) -> Self {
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

    pub(super) fn checked(self, round: u32) -> Self {
        let folder = format!("review/round-{round}");
        let spec = self.text("spec.md");
        let verification = self.text("verification.md");
        self.with(&format!("{folder}/spec-before.md"), spec)
            .with(&format!("{folder}/verification-before.md"), verification)
            .with(&format!("{folder}/spec-check.md"), spec_check(round))
    }

    pub(super) fn noted(self, round: u32) -> Self {
        self.with(
            &format!("review/round-{round}/review-human.md"),
            "CHANGES\n- [Important] What: redo it\n=== END OF REVIEW ===\n",
        )
    }

    pub(super) fn drifted(self, round: u32) -> Self {
        self.with(&format!("review/round-{round}/drift.md"), "# Drift\n")
    }

    pub(super) fn visits(self, entries: &[String]) -> Self {
        self.with(
            "needs-human.md",
            format!("# Needs human: a\n\n{}", entries.concat()),
        )
    }

    pub(super) fn text(&self, name: &str) -> Vec<u8> {
        self.0
            .files
            .get(name)
            .cloned()
            .flatten()
            .unwrap_or_default()
    }

    /// Round 1 complete and clean.
    pub(super) fn clean() -> Self {
        Self::built(&[]).reviewed(1, "PASS", "PASS")
    }

    /// Round 1 with a finding, reworked, and round 2 complete with `verdict` and `second`.
    pub(super) fn second_round(verdict: &str, second: &str) -> Self {
        Self::built(&[1])
            .reviewed(1, "CHANGES", "PASS")
            .checked(1)
            .reviewed(2, verdict, second)
    }
}

pub(super) fn missing(condition: Condition) -> Stage {
    Stage::NeedsHuman(Waiting::Missing(condition))
}

pub(super) fn round_problems(round: u32, drift: bool) -> Stage {
    missing(Condition::RoundProblems { round, drift })
}

pub(super) fn spec_check_of(round: u32, outstanding: &[Finding]) -> Stage {
    Stage::NeedsSpecCheck {
        round,
        outstanding: outstanding.to_vec(),
    }
}

pub(super) fn finding(round: u32) -> Finding {
    Finding::Review {
        round,
        file: format!("review/round-{round}/review-code.md"),
        items: vec!["- [Important] a.html:1 - What: x Why: y Fix: z".to_owned()],
    }
}

#[track_caller]
pub(super) fn stage_is(folder: &Folder, stage: Stage, column: Column) {
    let found = folder.stage();
    assert_eq!(found, stage);
    assert_eq!(found.column(), column, "{}", found.name());
}

/// Round 1 complete and waiting for the action of the human.
pub(super) fn human_round() -> Folder {
    Folder::built(&[])
        .with("verification.md", human_verification())
        .reviewed(1, "PASS", "PASS")
        .with("review/round-1/acceptance.md", human_acceptance(1, None))
        .without("review/round-1/evidence/ac-2-halaman-kontak.png")
}
