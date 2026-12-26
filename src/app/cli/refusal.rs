//! The message of an action that a task refused.

use argani_core::actions::{Error, Refusal};
use argani_core::checker::Violation;
use argani_core::home::FoundTask;
use argani_core::snapshot;
use argani_messages::{Language, key, label};

use super::answer::Answer;
use super::call::Call;
use super::report;
use super::result::{Message, ResultKind, Role};

/// How the messages of a refusal name the action.
pub struct Refused<'a> {
    pub action: &'a str,
    /// What to run again after the items of a rejected document are fixed.
    pub command: &'a str,
}

/// `artifact-invalid` with every rule of `violations`.
pub fn violations(language: Language, violations: &[Violation], command: &str) -> Answer {
    let mut files: Vec<&str> = violations.iter().map(|found| found.file.as_str()).collect();
    files.dedup();
    let texts: Vec<String> = violations
        .iter()
        .map(|found| found.message(language))
        .collect();
    let values = [
        ("file", &*files.join(", ")),
        ("violations", &*texts.join(" ")),
        ("command", command),
    ];
    Answer::report(language, key::ARTIFACT_INVALID, Role::Cause, &values)
}

pub fn answer(call: &Call, task: &FoundTask, refused: &Refused<'_>, error: Error) -> Answer {
    let refusal = match error {
        Error::Refused(refusal) => refusal,
        Error::Home(error) => return call.failed(&error),
        Error::Snapshot(error) => return snapshot_error(call, task, &error),
    };
    let language = call.language;
    let code = task.code.to_string();
    let message = refusal.key();
    let report = |values: &[(&str, &str)]| Answer::report(language, message, Role::Cause, values);
    let text = |label_key| label(language, label_key, &[]).unwrap_or_default();
    match &refusal {
        Refusal::TaskClosed { cancelled, .. } => {
            let state = text(if *cancelled {
                key::STATE_CANCELLED
            } else {
                key::STATE_DONE
            });
            report(&[("task", &code), ("state", &state)])
        }
        Refusal::NotAllowed { column, .. } => {
            // The two that every open task takes; no list of the others exists yet.
            let actions = format!("/argani:task cancel {code}, /argani:task link {code}");
            report(&[
                ("action", refused.action),
                ("task", &code),
                ("column", column.name()),
                ("actions", &actions),
            ])
        }
        Refusal::ReworkNoReview { .. } | Refusal::TimeLimitReasonMissing { .. } => {
            report(&[("task", &code)])
        }
        Refusal::NoDiffTaskActive { active, title, .. } => report(&[
            ("project", &task.project),
            ("activeTask", &active.to_string()),
            ("activeTitle", title),
            ("task", &code),
        ]),
        Refusal::ActionRunning { .. } => {
            let holder = text(key::ACTION_RUNNING_HOLDER_UNKNOWN);
            report(&[
                ("action", refused.action),
                ("task", &code),
                ("holder", &holder),
            ])
        }
        Refusal::NotWaiting { column, .. } => report(&[("task", &code), ("column", column.name())]),
        Refusal::Unreadable { problem, .. } => {
            let project_file = call.home.project_folder(&task.project).join("project.json");
            let (cause, action) = problem.message(language, &code, &task.folder, &project_file);
            let mut answer = Answer::new(ResultKind::EnvironmentError);
            answer.messages.push(Message {
                key: message,
                text: format!("{cause}\n{action}"),
            });
            answer
        }
        Refusal::Violations(found) => match found.as_slice() {
            // A refused value of the input, which has no document to name.
            [only] if only.key == key::TIME_LIMIT_INVALID => {
                let mut answer = Answer::new(ResultKind::Rejected);
                answer.messages.push(Message {
                    key: only.key,
                    text: only.message(language),
                });
                answer
            }
            _ => violations(language, found, refused.command),
        },
        // The first is a usage error and the second needs the answer; neither comes here. The
        // last belongs to the actions of release phase 4.
        Refusal::NoteMissing
        | Refusal::AnswerInvalid { .. }
        | Refusal::AcceptanceResultUnrecorded { .. } => {
            report::internal(language, call, concat!(file!(), ":", line!()))
        }
    }
}

fn snapshot_error(call: &Call, task: &FoundTask, error: &snapshot::Error) -> Answer {
    let language = call.language;
    let code = task.code.to_string();
    let report =
        |message, values: &[(&str, &str)]| Answer::report(language, message, Role::Cause, values);
    let megabytes = |bytes: u64| format!("{} MB", bytes / 1_000_000);
    match error {
        snapshot::Error::TooLarge { size, largest } => {
            let largest: Vec<String> = largest
                .iter()
                .map(|(name, size)| format!("{name} ({})", megabytes(*size)))
                .collect();
            report(
                key::SNAPSHOT_TOO_LARGE,
                &[
                    ("project", &task.project),
                    ("size", &megabytes(*size)),
                    ("largest", &largest.join(", ")),
                    ("task", &code),
                ],
            )
        }
        snapshot::Error::Invalid { file } => report(
            key::SNAPSHOT_INVALID,
            &[
                ("project", &task.project),
                ("task", &code),
                ("problem", &file.display().to_string()),
            ],
        ),
        snapshot::Error::DiffTimeout => report(
            key::SNAPSHOT_DIFF_TIMEOUT,
            &[("project", &task.project), ("task", &code)],
        ),
        snapshot::Error::SchemaNewer { file, found } => report(
            key::HOME_SCHEMA_NEWER,
            &[
                ("file", &file.display().to_string()),
                ("found", &found.to_string()),
                ("supported", &snapshot::SCHEMA_VERSION.to_string()),
            ],
        ),
        snapshot::Error::Io { file, source } => report::io_error(language, file, source),
    }
}
