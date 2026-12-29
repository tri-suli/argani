//! One test per row of the stage table of FR-ART-018, and one per pair of rules whose order
//! decides.

pub(crate) use std::fs;
pub(crate) use std::path::Path;

pub(crate) use argani_messages::Language;

pub(crate) use super::{Column, Condition, Finding, Stage, TaskProblem, Waiting, derive};
pub(crate) use crate::checker::Gate;
pub(crate) use crate::home::{Project, TaskSnapshot, parse_project};

pub(crate) fn fixture(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/server/fixtures")
        .join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{name}: {error}"))
}

pub(crate) fn project_with(extra: &str) -> Project {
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

pub(crate) fn intent_with(status: &str, head: &str, questions: &str) -> String {
    fixture("intent/valid-contact-page.md")
        .replace("Status: draft", &format!("Status: {status}{head}"))
        .replace(
            "## Questions for human\nNone",
            &format!("## Questions for human\n{questions}"),
        )
}

/// Set in a child run: `Folder::stage` then also reads the folder from a disk.
pub(crate) const ON_DISK: &str = "ARGANI_TEST_STAGE_ON_DISK";
pub(crate) const APPROVED: &str = "approved by argani on 2026-12-04";
pub(crate) const QUESTION: &str = "Question: a?\nContext: b.";
pub(crate) const SECOND_QUESTION: &str = "Question: c?\nContext: d.";

pub(crate) fn intent(status: &str) -> String {
    intent_with(status, "", "None")
}

pub(crate) fn spec_with(status: &str, head: &str, questions: &str) -> String {
    fixture("spec/valid-contact-page.md")
        .replace("Status: draft", &format!("Status: {status}{head}"))
        .replace(
            "## Questions for human\nNone",
            &format!("## Questions for human\n{questions}"),
        )
}

pub(crate) fn spec(status: &str) -> String {
    spec_with(status, "", "None")
}

pub(crate) fn verification() -> String {
    fixture("verification/valid-command-and-agent-check.md")
}

pub(crate) fn human_verification() -> String {
    fixture("verification/valid-human-action.md")
}

pub(crate) fn build_with(questions: &str, reworked: &[u32]) -> String {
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

pub(crate) fn build(reworked: &[u32]) -> String {
    build_with("None", reworked)
}

pub(crate) fn review(verdict: &str) -> String {
    let finding = match verdict {
        "PASS" => "",
        _ => "- [Important] a.html:1 - What: x Why: y Fix: z\n",
    };
    format!("{verdict}\n{finding}=== END OF REVIEW ===\n")
}

pub(crate) fn acceptance(round: u32, second: &str) -> String {
    let passed = fixture("acceptance/valid-command-and-agent-check.md")
        .replace("Round: 1", &format!("Round: {round}"));
    let (first, rest) = passed.split_once("## AC-2").unwrap_or_default();
    format!("{first}## AC-2{}", rest.replacen("PASS", second, 1))
}

/// The second criterion answered by the human, or not yet in the file.
pub(crate) fn human_acceptance(round: u32, second: Option<(u32, &str, &str)>) -> String {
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

pub(crate) fn decision(word: &str, round: u32) -> String {
    let name = match word {
        "APPROVE" => "decision/valid-approve.md",
        _ => "decision/valid-escalate.md",
    };
    fixture(name).replace("Round: 2", &format!("Round: {round}"))
}

pub(crate) fn spec_check(round: u32) -> String {
    fixture("spec-check/valid-implementation-cause.md")
        .replace("Round: 1", &format!("Round: {round}"))
}

pub(crate) fn returned(gate: &str, number: u32) -> String {
    let title = if gate == "intent" { "Intent" } else { "Spec" };
    format!(
        "# {title} return: a\n\nReturn: {number}\n\n## Problems\n\
         - {gate}.md AC-1 - Problem: vague Why: cannot plan\n\n=== END OF RETURN ===\n"
    )
}

pub(crate) fn handover(round: u32) -> String {
    format!(
        "# Handover: a\n\nRound: {round}\nMethod: none\nVia: argani\n\n\
         Completed: 2026-12-04T10:00:00Z\n"
    )
}

/// One entry of `needs-human.md`; `rest` is what follows `Source:`.
pub(crate) fn visit(
    number: u32,
    reason: &str,
    round: Option<u32>,
    source: &str,
    rest: &str,
) -> String {
    let round = round.map_or_else(String::new, |round| format!("Round: {round}\n"));
    // An entry that asks nothing cannot be read while it is open.
    let asked = if rest.contains("Question:") {
        ""
    } else {
        "Question: a?\n"
    };
    format!(
        "## Visit {number}\nReason: {reason}\nStage: needs-review\n{round}\
         Asked: 2026-12-03T10:15:00Z\nSource: {source}\n{asked}{rest}\n"
    )
}

pub(crate) const ANSWERED: &str = "Answered: 2026-12-03T11:00:00Z\nVia: cli\n";

pub(crate) fn asked(questions: &str, answered: bool) -> String {
    let answers = if answered {
        format!("Answer: text\n~~~text\nyes\n~~~\n{ANSWERED}")
    } else {
        String::new()
    };
    format!("{questions}\n{answers}")
}

/// The folder of a task.
#[derive(Clone)]
pub(crate) struct Folder(pub(crate) TaskSnapshot);

impl Folder {
    pub(crate) fn new() -> Self {
        Self(TaskSnapshot::default()).with("request.md", "Add a contact page\n")
    }

    pub(crate) fn with(mut self, name: &str, content: impl Into<Vec<u8>>) -> Self {
        self.0.files.insert(name.to_owned(), Some(content.into()));
        self
    }

    pub(crate) fn without(mut self, name: &str) -> Self {
        self.0.files.remove(name);
        self
    }

    pub(crate) fn unreadable(mut self, name: &str) -> Self {
        self.0.files.insert(name.to_owned(), None);
        self
    }

    pub(crate) fn stage(&self) -> Stage {
        let memory = derive(Some(&self.0), Some(&project_with("")));
        let unreadable = self.0.files.values().any(Option::is_none);
        if unreadable || std::env::var_os(ON_DISK).is_none() {
            return memory;
        }
        // The same from the files on a disk, which deriving leaves as they are (FR-ART-018).
        let disk = tempfile::tempdir().unwrap();
        for (name, content) in &self.0.files {
            let file = disk.path().join(name);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, content.as_deref().unwrap()).unwrap();
        }
        let before = TaskSnapshot::read(disk.path()).unwrap();
        let stage = derive(Some(&before), Some(&project_with("")));
        assert_eq!(TaskSnapshot::read(disk.path()).unwrap(), before);
        assert_eq!(stage, memory);
        stage
    }

    pub(crate) fn intent_approved() -> Self {
        Self::new().with("intent.md", intent(APPROVED))
    }

    pub(crate) fn spec_approved() -> Self {
        Self::intent_approved()
            .with("spec.md", spec(APPROVED))
            .with("verification.md", verification())
    }

    pub(crate) fn built(reworked: &[u32]) -> Self {
        Self::spec_approved()
            .with("plan.md", fixture("plan/valid-contact-page.md"))
            .with("build.md", build(reworked))
    }

    /// Opens round `round` with the checklist `code`.
    pub(crate) fn opened(self, round: u32) -> Self {
        let folder = format!("review/round-{round}");
        self.with(
            &format!("{folder}/checklists.md"),
            format!("# Checklists: round {round}\n- code\n"),
        )
        .with(&format!("{folder}/change.diff"), "diff\n")
    }

    /// Opens round `round` and fills in the review and the result of `AC-2`.
    pub(crate) fn reviewed(self, round: u32, verdict: &str, second: &str) -> Self {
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

    pub(crate) fn checked(self, round: u32) -> Self {
        let folder = format!("review/round-{round}");
        let spec = self.text("spec.md");
        let verification = self.text("verification.md");
        self.with(&format!("{folder}/spec-before.md"), spec)
            .with(&format!("{folder}/verification-before.md"), verification)
            .with(&format!("{folder}/spec-check.md"), spec_check(round))
    }

    pub(crate) fn noted(self, round: u32) -> Self {
        self.with(
            &format!("review/round-{round}/review-human.md"),
            "CHANGES\n- [Important] What: redo it\n=== END OF REVIEW ===\n",
        )
    }

    pub(crate) fn drifted(self, round: u32) -> Self {
        self.with(&format!("review/round-{round}/drift.md"), "# Drift\n")
    }

    pub(crate) fn visits(self, entries: &[String]) -> Self {
        self.with(
            "needs-human.md",
            format!("# Needs human: a\n\n{}", entries.concat()),
        )
    }

    pub(crate) fn text(&self, name: &str) -> Vec<u8> {
        self.0
            .files
            .get(name)
            .cloned()
            .flatten()
            .unwrap_or_default()
    }

    /// Round 1 complete and clean.
    pub(crate) fn clean() -> Self {
        Self::built(&[]).reviewed(1, "PASS", "PASS")
    }

    /// Round 1 with a finding, reworked, and round 2 complete with `verdict` and `second`.
    pub(crate) fn second_round(verdict: &str, second: &str) -> Self {
        Self::built(&[1])
            .reviewed(1, "CHANGES", "PASS")
            .checked(1)
            .reviewed(2, verdict, second)
    }
}

pub(crate) fn missing(condition: Condition) -> Stage {
    Stage::NeedsHuman(Waiting::Missing(condition))
}

pub(crate) fn round_problems(round: u32, drift: bool) -> Stage {
    missing(Condition::RoundProblems { round, drift })
}

pub(crate) fn spec_check_of(round: u32, outstanding: &[Finding]) -> Stage {
    Stage::NeedsSpecCheck {
        round,
        outstanding: outstanding.to_vec(),
    }
}

pub(crate) fn finding(round: u32) -> Finding {
    Finding::Review {
        round,
        file: format!("review/round-{round}/review-code.md"),
        items: vec!["- [Important] a.html:1 - What: x Why: y Fix: z".to_owned()],
    }
}

#[track_caller]
pub(crate) fn stage_is(folder: &Folder, stage: Stage, column: Column) {
    let found = folder.stage();
    assert_eq!(found, stage);
    assert_eq!(found.column(), column, "{}", found.name());
}

/// Round 1 complete and waiting for the action of the human.
pub(crate) fn human_round() -> Folder {
    Folder::built(&[])
        .with("verification.md", human_verification())
        .reviewed(1, "PASS", "PASS")
        .with("review/round-1/acceptance.md", human_acceptance(1, None))
        .without("review/round-1/evidence/ac-2-halaman-kontak.png")
}

#[test]
fn checks_no_file_that_is_no_artifact() {
    let environment = crate::checker::Environment {
        program_exists: &|_| true,
        screenshot_tool: true,
        recorded_criteria: &[],
        working_file: &|_| None,
    };
    let snapshot = TaskSnapshot::default();

    let found = super::check_artifact(&snapshot, &project_with(""), "notes.md", &environment);

    assert!(found.is_none());
}
