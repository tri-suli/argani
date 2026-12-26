//! The message of what stopped a subcommand.

use argani_core::home::{self, ArganiHome, Error, RegistryProblem, SCHEMA_VERSION};
use argani_messages::{Language, key, label};
use argani_platform::clock;

use super::answer::Answer;
use super::call::internal_error;
use super::forms::Matched;
use super::result::Role;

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
    let internal = || internal_error(home, language, name, file!(), clock::now());
    let report = |values: &[(&str, &str)]| {
        let message = error.key().unwrap_or(key::INTERNAL_ERROR);
        Answer::report(language, message, Role::Cause, values)
    };
    let shown = |path: &std::path::Path| path.display().to_string();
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
            project,
            file,
            violations,
        } => {
            let Some(violation) = violations.first() else {
                return internal();
            };
            let values = [
                ("project", project.as_str()),
                ("key", &violation.key),
                ("problem", &violation.problem_text(language)),
                (
                    "suggestion",
                    &violation.suggestion_text(language).unwrap_or_default(),
                ),
                ("file", &shown(file)),
            ];
            // `(file)` stands for a file that cannot be read at all.
            let role = if violation.key == "(file)" {
                Role::Cause
            } else {
                Role::InvalidValue
            };
            Answer::report(language, key::PROJECT_CONFIG_INVALID, role, &values)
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
        Error::ProjectNotRegistered { directory, .. } => {
            report(&[("directory", &shown(directory))])
        }
        Error::TaskNotFound { task } => report(&[("task", task)]),
        Error::Io { path, source } => io_error(language, &shown(path), source),
        // No subcommand that is built can meet the others.
        _ => internal(),
    }
}
