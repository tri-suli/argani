//! The sync action, which records what a task waits for from the human, and the answer action
//! (FR-ART-018, FR-ART-023, PRD-03 10.7.2, PRD-04 10.7.2).

use crate::checker::Environment;
use crate::checker::reading::{self, Visit};
use crate::factory::SessionId;
use crate::home::{FoundTask, Timestamp};
use crate::stage::{Stage, Waiting};

use super::approval::{approved, check_documents};
use super::direction::{Target, Via, cancellation, open};
use super::framework::{Actions, Current, Plan, Refusal, Result, Write, fenced, readable, text};
use super::spec_check::copies;

const NEEDS_HUMAN: &str = "needs-human.md";

/// An answer of the human to the open entry.
#[derive(Clone, Debug)]
pub struct Answer {
    /// The visit that the form or the command showed; `None` takes the open one.
    pub visit: Option<u32>,
    pub reply: Reply,
    pub via: Via,
}

#[derive(Clone, Debug)]
pub enum Reply {
    Cancel,
    /// One reply for each question of an `agent-question` entry, with its number from 1.
    Questions(Vec<(u32, QuestionReply)>),
    Note(String),
    /// The result of each criterion that needs an action of the human; true is `PASS`.
    Results {
        results: Vec<(u32, bool)>,
        note: Option<String>,
    },
    Retry,
    /// Argani's own agent does the role of a project agent that cannot be used.
    Argani,
    Approve,
    Done {
        link: Option<String>,
        note: Option<String>,
    },
}

#[derive(Clone, Debug)]
pub enum QuestionReply {
    Choices(Vec<u32>),
    Other(String),
    Text(String),
}

/// What is wrong with a refused answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AnswerProblem {
    /// This reason does not take this kind of answer.
    Form,
    /// A question or a criterion has no answer, or has two.
    Missing,
    /// There is no such question or criterion.
    Unknown,
    /// The chosen numbers do not fit the choices.
    Choice,
    /// A text is empty.
    Empty,
}

fn invalid(question: u32, problem: AnswerProblem) -> Refusal {
    Refusal::AnswerInvalid { question, problem }
}

/// What `text` says, refused when it says nothing.
fn said(question: u32, text: &str) -> std::result::Result<&str, Refusal> {
    let text = text.trim();
    if text.is_empty() {
        return Err(invalid(question, AnswerProblem::Empty));
    }
    Ok(text)
}

fn with_note(word: &str, note: &str) -> String {
    format!("Answer: {word}\n{}", fenced(note))
}

/// The answer lines of one question block.
fn question_answer(
    number: u32,
    block: &str,
    reply: &QuestionReply,
) -> std::result::Result<String, Refusal> {
    let (choice, options) = reading::choice(block);
    match reply {
        QuestionReply::Choices(chosen) => {
            let mut unique = chosen.clone();
            unique.sort_unstable();
            unique.dedup();
            let fits = unique.len() == chosen.len()
                && chosen
                    .iter()
                    .all(|n| (1..=options).contains(&(*n as usize)))
                && match choice.as_deref() {
                    Some("single") => chosen.len() == 1,
                    Some(_) => !chosen.is_empty(),
                    None => false,
                };
            if !fits {
                return Err(invalid(number, AnswerProblem::Choice));
            }
            let chosen: Vec<String> = chosen.iter().map(u32::to_string).collect();
            Ok(format!("Answer: {}\n", chosen.join(", ")))
        }
        QuestionReply::Other(text) if choice.is_some() => {
            Ok(with_note("other", said(number, text)?))
        }
        QuestionReply::Text(text) if choice.is_none() => Ok(with_note("text", said(number, text)?)),
        QuestionReply::Other(_) | QuestionReply::Text(_) => {
            Err(invalid(number, AnswerProblem::Form))
        }
    }
}

/// The `Answer:` lines of the entry, one string per question, refused when the reply does not fit
/// the reason of the entry.
fn answer_lines(visit: &Visit, reply: &Reply) -> std::result::Result<Vec<String>, Refusal> {
    let form = || invalid(1, AnswerProblem::Form);
    let line = match (visit.reason.as_str(), reply) {
        ("agent-question", Reply::Questions(replies)) => {
            let count = visit.questions.len();
            if let Some((number, _)) = replies
                .iter()
                .find(|(number, _)| !(1..=count).contains(&(*number as usize)))
            {
                return Err(invalid(*number, AnswerProblem::Unknown));
            }
            return (1..)
                .zip(&visit.questions)
                .map(|(number, block)| {
                    let mut own = replies.iter().filter(|(n, _)| *n == number);
                    match (own.next(), own.next()) {
                        (Some((_, reply)), None) => question_answer(number, block, reply),
                        _ => Err(invalid(number, AnswerProblem::Missing)),
                    }
                })
                .collect();
        }
        (
            "review-rounds-used-up"
            | "change-outside-task"
            | "repeated-change-outside-task"
            | "returns-used-up",
            Reply::Note(note),
        ) => with_note("text", said(1, note)?),
        ("human-action-needed", Reply::Results { results, note }) => {
            let wanted: Vec<u32> = visit
                .questions
                .iter()
                .flat_map(|block| block.lines())
                .filter_map(|line| line.strip_prefix("AC-")?.split_once(':')?.0.parse().ok())
                .collect();
            if let Some((criterion, _)) = results.iter().find(|(n, _)| !wanted.contains(n)) {
                return Err(invalid(*criterion, AnswerProblem::Unknown));
            }
            let mut parts = Vec::new();
            for criterion in wanted {
                let mut own = results.iter().filter(|(n, _)| *n == criterion);
                let (Some((_, passed)), None) = (own.next(), own.next()) else {
                    return Err(invalid(criterion, AnswerProblem::Missing));
                };
                let result = if *passed { "PASS" } else { "FAIL" };
                parts.push(format!("AC-{criterion} {result}"));
            }
            let parts = parts.join(", ");
            match note
                .as_deref()
                .map(str::trim)
                .filter(|note| !note.is_empty())
            {
                Some(note) => with_note(&parts, note),
                None => format!("Answer: {parts}\n"),
            }
        }
        ("agent-failed" | "handover-uncertain" | "project-agent-issue", Reply::Retry) => {
            "Answer: RETRY\n".to_owned()
        }
        ("project-agent-issue", Reply::Argani) => "Answer: ARGANI\n".to_owned(),
        ("protocol-approval", Reply::Approve) => "Answer: APPROVE\n".to_owned(),
        ("handover-uncertain", Reply::Done { link, note }) => {
            let word = match link {
                Some(link) => {
                    let link = said(1, link)?;
                    if link.contains(char::is_whitespace) {
                        return Err(form());
                    }
                    format!("DONE {link}")
                }
                None => "DONE".to_owned(),
            };
            match note
                .as_deref()
                .map(str::trim)
                .filter(|note| !note.is_empty())
            {
                Some(note) => with_note(&word, note),
                None => format!("Answer: {word}\n"),
            }
        }
        _ => return Err(form()),
    };
    Ok(vec![line])
}

/// `content` with each answer below its question and the end of the last entry.
fn answered(content: &str, answers: &[String], end: &str) -> String {
    let starts = reading::question_lines(content);
    let mut found = String::new();
    let mut next = answers.iter();
    for (index, line) in content.trim_end().lines().enumerate() {
        // The answer of a question goes just above the next one.
        if starts.iter().skip(1).any(|start| *start == index + 1)
            && let Some(answer) = next.next()
        {
            found += answer;
        }
        found += line;
        found.push('\n');
    }
    next.for_each(|answer| found += answer);
    found + end
}

/// The document that the approval of the pending `stage` approves; `None` for the handover, which
/// the entry itself approves.
fn approval_target(stage: &str) -> Option<Target> {
    match stage {
        "needs-intent-approval" => Some(Target::Intent),
        "needs-spec-approval" => Some(Target::Spec),
        _ => None,
    }
}

/// The writes that an answer makes besides the entry, which comes after them.
fn effects(
    actions: &Actions<'_>,
    task: &FoundTask,
    current: &Current,
    visit: &Visit,
    answer: &Answer,
) -> Vec<Write> {
    let file = |name: String, content: String| Write::File {
        name,
        content: content.into_bytes(),
    };
    let timestamp = Timestamp::from(actions.now());
    match &answer.reply {
        // Written already when an earlier cancellation left its entry open.
        Reply::Cancel if current.snapshot.files.contains_key("cancel.md") => Vec::new(),
        Reply::Cancel => vec![cancellation(task, timestamp, None, answer.via)],
        Reply::Note(note)
            if matches!(
                visit.reason.as_str(),
                "review-rounds-used-up" | "change-outside-task"
            ) =>
        {
            // The round of the entry, so that a second try writes the same file.
            let round = visit.round.unwrap_or_default() + 1;
            vec![super::direction::human_review(round, note)]
        }
        Reply::Approve => {
            let Some(target) = approval_target(&visit.stage) else {
                return Vec::new();
            };
            let name = target.file();
            let document = approved(text(current, name), "human", &timestamp.date());
            vec![file(name.to_owned(), document)]
        }
        Reply::Done { link, note } => {
            // The round that the decision approved.
            let round = reading::round(text(current, "decision.md"))
                .or(visit.round)
                .unwrap_or_default();
            let mut content = format!(
                "# Handover: {}\n\nRound: {round}\nMethod: human\nVia: {}\n",
                task.title,
                answer.via.name()
            );
            // The steps that were already done for this round stay recorded.
            let old = text(current, "handover.md");
            if old.lines().any(|line| line == format!("Round: {round}"))
                && let Some(start) = old.find("\n## ")
            {
                let steps = old[start..]
                    .split("\nCompleted:")
                    .next()
                    .unwrap_or_default();
                content += &format!("{}\n", steps.trim_end());
            }
            content.push('\n');
            if let Some(link) = link {
                content += &format!("Link: {}\n", link.trim());
            }
            if let Some(note) = note
                .as_deref()
                .map(str::trim)
                .filter(|note| !note.is_empty())
            {
                content += &fenced(note);
            }
            content += &format!("Completed: {}\n", timestamp.to_seconds());
            vec![file("handover.md".to_owned(), content)]
        }
        _ => Vec::new(),
    }
}

/// Step 2 of the sync action: the entry that the stage misses.
fn missing_entry(actions: &Actions<'_>, task: &FoundTask, current: &Current) -> Option<Write> {
    let Stage::NeedsHuman(Waiting::Missing(condition)) = &current.stage else {
        return None;
    };
    Some(Write::File {
        name: NEEDS_HUMAN.to_owned(),
        content: actions.with_entry(task, current, condition).into_bytes(),
    })
}

/// What an answer of the human has to fit.
pub struct OpenEntry {
    pub number: u32,
    pub reason: String,
    /// The name of the stage that it was asked in.
    pub stage: String,
    /// For each question that offers choices, whether it takes more than one.
    pub choices: Vec<Option<bool>>,
}

impl Actions<'_> {
    /// Refuses a finished task with `task-closed`, and one that cannot be read with what stops
    /// it; both go before what is wrong with an answer (FR-UXF-012). Read without a lock, as
    /// `open_entry` is.
    pub fn ensure_open(&self, task: &FoundTask) -> Result<()> {
        let current = self.current(task)?;
        open(task, &current)?;
        readable(task, &current)
    }

    /// The entry of `needs-human.md` that waits for its answer. Read without a lock: an answer
    /// names its visit, so that one for an entry that has changed is refused.
    pub fn open_entry(&self, task: &FoundTask) -> Result<Option<OpenEntry>> {
        let current = self.current(task)?;
        let visit = reading::visits(text(&current, NEEDS_HUMAN)).pop();
        Ok(visit
            .filter(|visit| !visit.answered)
            .map(|visit| OpenEntry {
                number: visit.number,
                choices: visit
                    .questions
                    .iter()
                    .map(|block| reading::choice(block).0.map(|word| word != "single"))
                    .collect(),
                reason: visit.reason,
                stage: visit.stage,
            }))
    }

    /// Records what the task waits for, and keeps the copies that a spec check compares with.
    /// Running it twice writes nothing the second time.
    pub fn sync(&self, task: &FoundTask, session: Option<&SessionId>) -> Result<Stage> {
        self.write_task_of(session, task, |current| {
            if self.cancel_stopped(task, current) {
                return Ok(Plan {
                    closes_task: true,
                    ..Plan::default()
                });
            }
            open(task, current)?;
            let writes = match missing_entry(self, task, current) {
                Some(entry) => vec![entry],
                None => copies(current),
            };
            Ok(Plan {
                writes,
                ..Plan::default()
            })
        })
    }

    /// Records the answer to the open entry: its effect first, the entry last.
    pub fn answer(
        &self,
        task: &FoundTask,
        answer: &Answer,
        environment: &Environment<'_>,
    ) -> Result<Stage> {
        self.write_task(task, |current| {
            readable(task, current)?;
            let content = text(current, NEEDS_HUMAN);
            let entry = reading::visits(content)
                .pop()
                .filter(|visit| !visit.answered);
            // A `DONE` or `CANCEL` answer that stopped before its entry still has it to write.
            let cancelled = current.snapshot.files.contains_key("cancel.md");
            let shown = |visit: &Visit| answer.visit.is_none_or(|number| number == visit.number);
            let finishing = entry
                .as_ref()
                .filter(|visit| shown(visit))
                .is_some_and(|visit| match answer.reply {
                    Reply::Done { .. } => visit.reason == "handover-uncertain" && !cancelled,
                    Reply::Cancel => cancelled,
                    _ => false,
                });
            if !finishing {
                open(task, current)?;
            }
            let not_waiting = Refusal::NotWaiting {
                task: task.code.clone(),
                column: current.stage.column(),
            };
            let Some(visit) = entry else {
                // The human has not seen an entry that is added now.
                let writes = match missing_entry(self, task, current) {
                    Some(entry) => vec![entry],
                    None => copies(current),
                };
                return Ok(Plan {
                    writes,
                    then_refuse: Some(not_waiting),
                    ..Plan::default()
                });
            };
            if !shown(&visit) {
                return Err(not_waiting.into());
            }
            let timestamp = Timestamp::from(self.now());
            let (lines, end) = match answer.reply {
                Reply::Cancel => (Vec::new(), "Answer: CANCEL\n"),
                _ => (answer_lines(&visit, &answer.reply)?, ""),
            };
            let end = format!(
                "{end}Answered: {}\nVia: {}\n",
                timestamp.to_seconds(),
                answer.via.name()
            );
            if matches!(answer.reply, Reply::Approve)
                && let Some(target) = approval_target(&visit.stage)
            {
                check_documents(current, target, environment)?;
            }
            let mut writes = effects(self, task, current, &visit, answer);
            writes.push(Write::File {
                name: NEEDS_HUMAN.to_owned(),
                content: answered(content, &lines, &end).into_bytes(),
            });
            Ok(Plan {
                writes,
                closes_task: matches!(answer.reply, Reply::Cancel | Reply::Done { .. }),
                ..Plan::default()
            })
        })
    }
}

#[cfg(test)]
mod stops;
#[cfg(test)]
pub(super) mod tests;
