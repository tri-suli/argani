//! The message of what stopped a subcommand.

use std::path::{Path, PathBuf};

use argani_core::home::{
    self, ArganiHome, Error, PROJECT_SCHEMA_VERSION, RegistryProblem, SCHEMA_VERSION, Unreadable,
    Violation,
};
use argani_messages::{Language, key, label};
use argani_platform::clock;
use argani_platform::lock::{LockError, WAIT_LIMIT};

use super::answer::Answer;
use super::call::internal_error;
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
        // No subcommand that is built can meet the others.
        _ => internal(),
    }
}

/// Every violation of one project in one line, separated by `; ` (FR-BRD-006). `false` without one.
fn add_violations(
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
    let values = [
        ("project", project),
        ("key", &first.key),
        ("problem", &first.problem_text(language)),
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
