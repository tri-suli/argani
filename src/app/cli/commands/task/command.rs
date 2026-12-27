//! `argani task command`: runs a command of the human (PRD-02 10.1.1).

use std::path::PathBuf;

use argani_core::actions::{
    Actions, Answer as Reply, AnswerProblem, Error, LinkChange, Refusal, Reply as Said, Target, Via,
};
use argani_core::home::{self, FoundTask, TaskCode, TaskData};
use argani_core::stage::Stage;
use argani_messages::{key, label};

use crate::cli::answer::Answer;
use crate::cli::arguments::{Directory, ReviseTarget, TaskArgument};
use crate::cli::call::Call;
use crate::cli::environment::with_environment;
use crate::cli::grammar::{self, Link, Text};
use crate::cli::refusal::Refused;
use crate::cli::result::{ResultKind, Role};
use crate::cli::write::write;

pub fn run(
    call: &mut Call,
    text: &str,
    revise_target: Option<ReviseTarget>,
) -> Result<Answer, Answer> {
    let Some(command) = grammar::command(text) else {
        return Err(call.usage());
    };
    // Only `revise` has a target, and it needs one.
    if revise_target.is_some() != (command.action == "revise") {
        return Err(call.usage());
    }
    let task = call.task(&TaskArgument {
        task: command.task.to_owned(),
        directory: Directory {
            dir: command.directory.map(expanded),
        },
    })?;
    Ok(match command.action {
        "answer" => answer(call, &task, &command),
        "cancel" => cancel(call, &task, command.rest),
        "revise" => match revise_target {
            Some(target) => revise(call, &task, target, command.rest),
            None => call.usage(),
        },
        "rework" => rework(call, &task, command.rest),
        "link" => link(call, &task, command.rest),
        // `rate` belongs to release phase 6.
        _ => call.not_built(),
    })
}

/// `~` stands for the home folder of the user.
fn expanded(directory: &str) -> PathBuf {
    match (directory.strip_prefix('~'), std::env::var_os("HOME")) {
        (Some(rest), Some(home)) if rest.is_empty() || rest.starts_with('/') => {
            PathBuf::from(home).join(rest.trim_start_matches('/'))
        }
        _ => PathBuf::from(directory),
    }
}

/// What a success message says about its task.
struct About {
    task: String,
    title: String,
    project: String,
}

impl About {
    fn new(task: &FoundTask) -> Self {
        Self {
            task: task.code.to_string(),
            title: task.title.clone(),
            project: task.project.clone(),
        }
    }

    fn values<'a>(&'a self, more: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let mut values = vec![
            ("task", self.task.as_str()),
            ("title", &self.title),
            ("project", &self.project),
        ];
        values.extend_from_slice(more);
        values
    }
}

fn of_command<T>(
    call: &Call,
    task: &FoundTask,
    command: &str,
    act: impl FnOnce(&Actions<'_>) -> Result<T, Error>,
    done: impl FnOnce(T) -> Answer,
) -> Answer {
    let action = format!("/argani:task {command}");
    let refused = Refused {
        action: &action,
        command: &format!("{action} {}", task.code),
    };
    write(call, task, None, &refused, act, done)
}

fn success(call: &Call, message: argani_messages::Key, values: &[(&str, &str)]) -> Answer {
    Answer::report(call.language, message, Role::Notice, values)
}

/// The reason of the open entry and the answers that it takes.
#[derive(Default)]
struct Asked {
    reason: String,
    forms: String,
}

enum Answered {
    Recorded(Stage),
    Cancelled,
    /// The question at fault, what is wrong, and what was asked.
    Invalid(u32, AnswerProblem, Asked),
}

fn answer(call: &Call, task: &FoundTask, command: &Text<'_>) -> Answer {
    let (visit, body) = grammar::visit(command.rest);
    if body.is_empty() {
        return call.usage();
    }
    let act = |actions: &Actions<'_>| {
        let open = actions.open_entry(task)?;
        let asked = open
            .as_ref()
            .map(|open| Asked {
                reason: open.reason.clone(),
                forms: forms(&open.reason, &open.choices),
            })
            .unwrap_or_default();
        // Without the entry that it is for, the action refuses before it looks at the reply.
        let fitting = open.filter(|open| visit.is_none_or(|number| number == open.number));
        let said = match &fitting {
            Some(open) => grammar::reply(&open.reason, &open.choices, body),
            None => Ok(Said::Retry),
        };
        let said = match said {
            Ok(said) => said,
            Err((question, problem)) => {
                actions.ensure_open(task)?;
                return Ok(Answered::Invalid(question, problem, asked));
            }
        };
        let cancels = matches!(said, Said::Cancel);
        // Only the approval of a spec looks at the working directory, for the commands of the
        // criteria.
        let stage = fitting.as_ref().map(|open| open.stage.as_str());
        let approves_spec =
            matches!(said, Said::Approve) && stage == Some(Stage::NeedsSpecApproval.name());
        if approves_spec {
            actions.ensure_open(task)?;
        }
        let reply = Reply {
            visit: visit.or(fitting.map(|open| open.number)),
            reply: said,
            via: Via::Cli,
        };
        match with_environment(task, approves_spec, |environment| {
            actions.answer(task, &reply, environment)
        })? {
            Ok(_) if cancels => Ok(Answered::Cancelled),
            Ok(stage) => Ok(Answered::Recorded(stage)),
            Err(Error::Refused(Refusal::AnswerInvalid { question, problem })) => {
                Ok(Answered::Invalid(question, problem, asked))
            }
            Err(error) => Err(error),
        }
    };
    of_command(call, task, command.action, act, |answered| match answered {
        Answered::Recorded(stage) => {
            let next = next_step(call, task, &stage);
            let about = About::new(task);
            let values = about.values(&[("next", &next)]);
            success(call, key::ANSWER_RECORDED, &values)
        }
        Answered::Cancelled => cancelled(call, task),
        Answered::Invalid(question, problem, asked) => invalid(call, question, problem, &asked),
    })
}

/// `answer-invalid`. The catalog has no words for the kind and the problem, so their names stand.
fn invalid(call: &Call, question: u32, problem: AnswerProblem, asked: &Asked) -> Answer {
    let problem = match problem {
        AnswerProblem::Form => "form",
        AnswerProblem::Missing => "missing",
        AnswerProblem::Unknown => "unknown",
        AnswerProblem::Choice => "choice",
        AnswerProblem::Empty => "empty",
    };
    let values = [
        ("question", &*question.to_string()),
        ("kind", &asked.reason),
        ("problem", problem),
        ("forms", &asked.forms),
    ];
    Answer::report(call.language, key::ANSWER_INVALID, Role::Cause, &values)
}

/// `task-cancelled`, with the reason that `cancel.md` holds: a cancellation that stopped keeps its
/// first one.
fn cancelled(call: &Call, task: &FoundTask) -> Answer {
    let none = label(call.language, key::TASK_CANCELLED_REASON_NONE, &[]);
    let file = std::fs::read_to_string(task.folder.join("cancel.md")).unwrap_or_default();
    let reason = file.lines().find_map(|line| line.strip_prefix("Reason: "));
    let shown = reason.map_or_else(|| none.unwrap_or_default(), str::to_owned);
    let about = About::new(task);
    let values = about.values(&[("reason", &shown)]);
    success(call, key::TASK_CANCELLED, &values)
}

fn cancel(call: &Call, task: &FoundTask, rest: &str) -> Answer {
    let reason = (!rest.is_empty()).then_some(rest);
    of_command(
        call,
        task,
        "cancel",
        |actions| actions.cancel(task, reason, Via::Cli),
        |_| cancelled(call, task),
    )
}

/// The answers that a reason takes, as PRD-04 10.7.2 and 10.7.3 write them.
fn forms(reason: &str, choices: &[Option<bool>]) -> String {
    let fixed: &[&str] = match reason {
        "agent-question" => &[],
        "human-action-needed" => &["AC-<n> PASS|FAIL [AC-<n> PASS|FAIL ...] [\"<catatan>\"]"],
        "handover-uncertain" => &["DONE [<tautan>] [\"<catatan>\"]", "RETRY"],
        "agent-failed" => &["RETRY"],
        "project-agent-issue" => &["RETRY", "ARGANI"],
        "protocol-approval" => &["APPROVE"],
        "time-limit-above-maximum" => &["ACCEPT", "LIMIT <durasi>"],
        _ => &["\"<catatan>\""],
    };
    let mut forms: Vec<String> = fixed.iter().map(|form| (*form).to_owned()).collect();
    if reason == "agent-question" {
        for (number, choice) in (1..).zip(choices) {
            let own: [&str; 2] = match choice {
                Some(false) => ["<n>", "other \"<teks>\""],
                Some(true) => ["<n>,<n>[,...]", "other \"<teks>\""],
                None => ["\"<teks>\"", "<satu-kata>"],
            };
            forms.extend(own.map(|form| format!("Q{number}: {form}")));
        }
    }
    forms.push("CANCEL".to_owned());
    forms.join(", ")
}

fn rework(call: &Call, task: &FoundTask, note: &str) -> Answer {
    of_command(
        call,
        task,
        "rework",
        |actions| actions.rework(task, note),
        |stage| {
            let next = next_step(call, task, &stage);
            let about = About::new(task);
            let values = about.values(&[("column", stage.column().name()), ("next", &next)]);
            success(call, key::TASK_REWORK_RECORDED, &values)
        },
    )
}

fn revise(call: &Call, task: &FoundTask, target: ReviseTarget, note: &str) -> Answer {
    let target = match target {
        ReviseTarget::Intent => Target::Intent,
        ReviseTarget::Spec => Target::Spec,
    };
    of_command(
        call,
        task,
        "revise",
        |actions| actions.revise(task, target, note, Via::Cli),
        |revised| {
            let document = match revised.target {
                Target::Intent => "intent.md",
                Target::Spec => "spec.md",
            };
            let next = next_step(call, task, &revised.stage);
            let about = About::new(task);
            let values = about.values(&[
                ("document", document),
                ("column", revised.stage.column().name()),
                ("next", &next),
            ]);
            success(call, key::TASK_REVISED, &values)
        },
    )
}

fn link(call: &Call, task: &FoundTask, rest: &str) -> Answer {
    let Some(wanted) = grammar::link(rest) else {
        return call.usage();
    };
    // An origin is named by its code or slug; one that is gone can still be removed by code.
    let origin = |word: &str| {
        call.home
            .find_task(word, Some(&task.project))
            .map(|found| found.code)
    };
    let change = match wanted {
        // A code goes to the action, which says why it is no origin.
        Link::Add(word, kind) => match TaskCode::parse(word).map_or_else(|| origin(word), Ok) {
            Err(home::Error::TaskNotFound { .. }) => return no_origin(call, word),
            found => found.map(|origin| LinkChange::Add { origin, kind }),
        },
        Link::Retype(kind) => Ok(LinkChange::Retype(kind)),
        Link::Remove(word) => TaskCode::parse(word)
            .map_or_else(|| origin(word), Ok)
            .map(LinkChange::Remove),
    };
    let change = match change {
        Ok(change) => change,
        Err(error) => return call.failed(&error),
    };
    of_command(
        call,
        task,
        "link",
        |actions| match actions.change_link(task, &change) {
            Ok(changed) => Ok(Ok(changed)),
            Err(Error::Home(
                error @ (home::Error::TaskLinkExists { .. } | home::Error::TaskLinkNotFound),
            )) => Ok(Err(error)),
            Err(error) => Err(error),
        },
        |changed| match changed {
            Ok(true) => link_changed(call, task, &change),
            Ok(false) => Answer::new(ResultKind::Ok),
            Err(error) => link_refused(call, task, &change, &error),
        },
    )
}

/// `fixes-origin-invalid` of a word that names no task.
fn no_origin(call: &Call, word: &str) -> Answer {
    let values = [("task", word), ("problem", word)];
    Answer::report(
        call.language,
        key::FIXES_ORIGIN_INVALID,
        Role::Cause,
        &values,
    )
}

fn link_changed(call: &Call, task: &FoundTask, change: &LinkChange) -> Answer {
    let language = call.language;
    let kind_name = |kind| match kind {
        argani_core::home::LinkKind::Fix => key::TASK_LINK_DETECTED_KIND_FIX,
        argani_core::home::LinkKind::FollowUp => key::TASK_LINK_DETECTED_KIND_FOLLOW_UP,
    };
    let with_kind = |message, kind| {
        let kind = label(language, kind_name(kind), &[]).unwrap_or_default();
        label(language, message, &[("kind", &kind)]).unwrap_or_default()
    };
    let (origin, text) = match change {
        LinkChange::Add { origin, kind } => (
            origin.to_string(),
            with_kind(key::TASK_LINK_CHANGED_CHANGE_CREATED, *kind),
        ),
        LinkChange::Retype(kind) => (
            TaskData::read(&task.folder, &task.code)
                .ok()
                .and_then(|data| data.continues)
                .map(|link| link.code)
                .unwrap_or_default(),
            with_kind(key::TASK_LINK_CHANGED_CHANGE_UPDATED, *kind),
        ),
        LinkChange::Remove(origin) => (
            origin.to_string(),
            label(language, key::TASK_LINK_CHANGED_CHANGE_REMOVED, &[]).unwrap_or_default(),
        ),
    };
    let code = task.code.to_string();
    let values = [
        ("task", code.as_str()),
        ("origin", &origin),
        ("change", &text),
    ];
    success(call, key::TASK_LINK_CHANGED, &values)
}

fn link_refused(call: &Call, task: &FoundTask, change: &LinkChange, error: &home::Error) -> Answer {
    let code = task.code.to_string();
    match error {
        home::Error::TaskLinkExists { origin } => {
            let values = [("task", code.as_str()), ("origin", origin)];
            Answer::report(call.language, key::TASK_LINK_EXISTS, Role::Cause, &values)
        }
        _ => {
            let target = match change {
                LinkChange::Remove(origin) => {
                    let origin = origin.to_string();
                    let values = [("origin", origin.as_str())];
                    label(call.language, key::TASK_LINK_NOT_FOUND_TARGET, &values)
                }
                _ => None,
            };
            let target = target.unwrap_or_default();
            let values = [("task", code.as_str()), ("target", &target)];
            Answer::report(
                call.language,
                key::TASK_LINK_NOT_FOUND,
                Role::Cause,
                &values,
            )
        }
    }
}

/// Whether `stage` still waits for a claim to run it, which decides the next step of a person.
fn next_step(call: &Call, task: &FoundTask, stage: &Stage) -> String {
    use argani_core::factory::ClaimFile;
    let held = match call.home.read_claim(&task.project, task.code.number) {
        Ok(ClaimFile::Present(claim)) => claim.is_held(argani_platform::clock::now()),
        Ok(ClaimFile::Newer(_)) => true,
        _ => false,
    };
    let next = if held && !matches!(stage, Stage::Done | Stage::Cancelled) {
        key::ANSWER_RECORDED_NEXT_SESSION
    } else {
        key::ANSWER_RECORDED_NEXT_NO_SESSION
    };
    let code = task.code.to_string();
    label(call.language, next, &[("task", &code)]).unwrap_or_default()
}
