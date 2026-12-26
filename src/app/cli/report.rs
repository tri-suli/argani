//! The message of what stopped a subcommand.

use std::path::{Path, PathBuf};

use argani_core::factory::CLAIM_HELD_FOR;
use argani_core::home::{
    self, ArganiHome, Error, PROJECT_SCHEMA_VERSION, RegistryProblem, SCHEMA_VERSION, Timestamp,
    Unreadable, Violation,
};
use argani_messages::{Language, key, label};
use argani_platform::clock;
use argani_platform::lock::{LockError, WAIT_LIMIT};

use super::answer::Answer;
use super::call::{Call, internal_error};
use super::forms::Matched;
use super::result::{Role, lock_error_key, result_of};

pub fn usage(language: Language, matched: &Matched) -> Answer {
    let (command, forms) = matched.usage();
    let values = [("command", command.as_str()), ("forms", &forms)];
    Answer::report(language, key::USAGE, Role::Cause, &values)
}

pub fn io_error(language: Language, file: &str, problem: &std::io::Error) -> Answer {
    let problem = problem.to_string();
    let values = [("file", file), ("problem", problem.as_str())];
    Answer::report(language, key::IO_ERROR, Role::Cause, &values)
}

/// An internal error that names the source line `location`.
pub fn internal(language: Language, call: &Call, location: &str) -> Answer {
    internal_error(
        Some(&call.home),
        language,
        &call.name,
        location,
        clock::now(),
    )
}

/// The catalog entry of `error` with its values. An error without one is an internal error.
pub fn core(
    language: Language,
    error: &home::Error,
    home: Option<&ArganiHome>,
    name: &str,
) -> Answer {
    let location = concat!(file!(), ":", line!());
    let internal = || internal_error(home, language, name, location, clock::now());
    let report = |values: &[(&str, &str)]| {
        let message = error.key().unwrap_or(key::INTERNAL_ERROR);
        Answer::report(language, message, Role::Cause, values)
    };
    let shown = |path: &Path| path.display().to_string();
    match error {
        Error::ArganiHomeInvalid { value } => report(&[("value", value)]),
        Error::ArganiHomeNotDirectory { home } | Error::HomeLegacyData { home } => {
            report(&[("home", &shown(home))])
        }
        Error::HomeFileInvalid { home, problem } => {
            let problem = label(language, *problem, &[]).unwrap_or_default();
            report(&[("home", &shown(home)), ("problem", &problem)])
        }
        Error::HomeSchemaNewer { file, found } => report(&[
            ("file", &shown(file)),
            ("found", &found.to_string()),
            ("supported", &SCHEMA_VERSION.to_string()),
        ]),
        Error::ConfigInvalid {
            unreadable,
            project,
            file,
            violations,
        } => {
            // A file that cannot be read is an environment error, a refused value a rejection.
            let role = if *unreadable {
                Role::Cause
            } else {
                Role::InvalidValue
            };
            let mut answer = Answer::new(result_of(key::PROJECT_CONFIG_INVALID, role));
            if !add_violations(&mut answer, language, project, file, violations) {
                return internal();
            }
            answer
        }
        Error::RegistryInconsistent { home, problem } => {
            let names = match problem {
                RegistryProblem::ProjectsShareDirectory(names)
                | RegistryProblem::ProjectsSharePrefix(names)
                | RegistryProblem::TaskFoldersClash(names) => names.join(", "),
                RegistryProblem::ProjectWithoutFile(name) => name.clone(),
            };
            report(&[("home", &shown(home)), ("problem", &names)])
        }
        Error::ProjectNotRegistered {
            directory,
            unreadable,
        } => {
            let mut answer = report(&[("directory", &shown(directory))]);
            if let Some(home) = home {
                add_unreadable(&mut answer, language, home, unreadable);
            }
            answer
        }
        Error::TaskNotFound { task } => report(&[("task", task)]),
        Error::Io { path, source } | Error::Lock(LockError::Io { path, source }) => {
            io_error(language, &shown(path), source)
        }
        Error::Lock(error @ LockError::Timeout { lock, holder }) => {
            // No text names what a lock guards, so its file does.
            let Some(Ok(target)) = home.map(|home| lock.path(home.root())) else {
                return internal();
            };
            let holder = match holder {
                Some(found) => {
                    let pid = found.pid.to_string();
                    let values = [("action", found.action.as_str()), ("pid", &pid)];
                    label(language, key::LOCK_TIMEOUT_HOLDER_KNOWN, &values)
                }
                None => label(language, key::LOCK_TIMEOUT_HOLDER_UNKNOWN, &[]),
            };
            let values = [
                ("target", shown(&target)),
                ("holder", holder.unwrap_or_default()),
                ("seconds", WAIT_LIMIT.as_secs().to_string()),
            ];
            let values = values
                .each_ref()
                .map(|(name, value)| (*name, value.as_str()));
            Answer::report(language, lock_error_key(error), Role::Cause, &values)
        }
        Error::TaskExists { task, slug } => report(&[("task", &task.to_string()), ("slug", slug)]),
        Error::SlugNotDerivable => report(&[]),
        // The catalog has no words for what is wrong with the origin.
        Error::FixesOriginInvalid { task } => {
            let task = task.to_string();
            report(&[("task", &task), ("problem", &task)])
        }
        Error::TaskDataInvalid { task, file } => {
            let task = task.to_string();
            let file = shown(file);
            let values = [("task", task.as_str()), ("file", &file)];
            let fix = label(language, key::TASK_DATA_INVALID_FIX_TASK_FILE, &values);
            report(&[
                ("task", &task),
                ("file", &file),
                ("problem", "-"),
                ("fix", &fix.unwrap_or_default()),
            ])
        }
        Error::SplitOrderCycle { task, cycle } => {
            let cycle: Vec<String> = cycle.iter().map(u32::to_string).collect();
            report(&[("task", &task.to_string()), ("cycle", &cycle.join(", "))])
        }
        Error::TaskBusy {
            task,
            claimed_at,
            last_activity,
        } => {
            let expiry = Timestamp::from(last_activity.time() + CLAIM_HELD_FOR);
            report(&[
                ("task", &task.to_string()),
                ("claimedAt", &claimed_at.to_seconds()),
                ("lastActivity", &last_activity.to_seconds()),
                ("claimExpiry", &expiry.to_seconds()),
            ])
        }
        Error::TaskTakenOver { task, time } => {
            report(&[("task", &task.to_string()), ("time", &time.to_seconds())])
        }
        Error::LedgerUnwritable { file, source } | Error::IndexUnwritable { file, source } => {
            report(&[("file", &shown(file)), ("problem", &source.to_string())])
        }
        // No subcommand that is built can meet the others.
        _ => internal(),
    }
}

/// `text` on one line, for a message that the PRD words as one.
pub(crate) fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Every violation of one project in one line, separated by `; ` (FR-BRD-006). `false` without one.
pub(crate) fn add_violations(
    answer: &mut Answer,
    language: Language,
    project: &str,
    file: &Path,
    violations: &[Violation],
) -> bool {
    let Some((first, others)) = violations.split_first() else {
        return false;
    };
    // The catalog words one violation; the others follow where its suggestion ends.
    let mut suggestion = first.suggestion_text(language).unwrap_or_default();
    for other in others {
        suggestion = format!("{suggestion}; {}", other.text(language));
    }
    // A key of the file may hold a line break. Not trimmed: a suggestion starts with a space.
    let flat = |text: &str| text.replace(char::is_control, " ");
    let (name, problem) = (flat(&first.key), flat(&first.problem_text(language)));
    let suggestion = flat(&suggestion);
    let values = [
        ("project", project),
        ("key", &name),
        ("problem", &problem),
        ("suggestion", &suggestion),
        ("file", &file.display().to_string()),
    ];
    answer.add(language, key::PROJECT_CONFIG_INVALID, &values);
    true
}

/// One more line for each project file that could not take part in the search (FR-BRD-003).
fn add_unreadable(
    answer: &mut Answer,
    language: Language,
    home: &ArganiHome,
    unreadable: &[PathBuf],
) {
    let projects = home.projects().unwrap_or_default();
    for entry in projects
        .iter()
        .filter(|entry| unreadable.contains(&entry.file))
    {
        match &entry.project {
            Err(Unreadable::Invalid(violations)) => {
                add_violations(answer, language, &entry.folder, &entry.file, violations);
            }
            Err(Unreadable::Newer { found }) => {
                let values = [
                    ("file", entry.file.display().to_string()),
                    ("found", found.to_string()),
                    ("supported", PROJECT_SCHEMA_VERSION.to_string()),
                ];
                let values = values
                    .each_ref()
                    .map(|(name, value)| (*name, value.as_str()));
                answer.add(language, key::HOME_SCHEMA_NEWER, &values);
            }
            Ok(_) => {}
        }
    }
}
