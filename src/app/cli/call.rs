//! One call of a subcommand: the Argani home, the language of its messages, and the checks that
//! come before the action.

use std::io::Write;
use std::panic::Location;
use std::path::Path;
use std::time::SystemTime;

use argani_core::events::{Envelope, Source};
use argani_core::guard::{project_info, task_language};
use argani_core::home::{self, ArganiHome, FoundTask, TaskCode};
use argani_messages::{Language, key};
use argani_platform::clock;
use serde_json::{Map, json};

use super::answer::Answer;
use super::arguments::{InputFile, TaskArgument, is_agent_session};
use super::forms::Matched;
use super::input;
use super::report;
use super::result::Role;

const AGENT_SESSION: &str = "ARGANI_AGENT_SESSION";

pub struct Call {
    pub home: ArganiHome,
    pub language: Language,
    /// The name of the subcommand in messages and events.
    pub name: String,
    matched: Matched,
}

/// The Argani home that the environment names.
pub fn locate_home() -> argani_core::home::Result<ArganiHome> {
    let user_home = std::env::var_os("HOME");
    let variable = std::env::var_os("ARGANI_HOME");
    ArganiHome::locate(variable.as_deref(), user_home.as_ref().map(Path::new))
}

/// The language of the project of `directory`, or of the working directory; English without one.
pub fn language_of(home: &ArganiHome, directory: Option<&Path>) -> Language {
    directory
        .map(Path::to_owned)
        .or_else(|| std::env::current_dir().ok())
        .and_then(|directory| home.resolve(&directory).ok())
        .map_or(Language::En, |found| {
            project_info(home, &found.project).language
        })
}

/// Says on standard error that the variable is ignored (FR-ARC-016).
pub fn warn_about_agent_session() {
    if std::env::var_os(AGENT_SESSION)
        .is_some_and(|value| !value.to_str().is_some_and(is_agent_session))
    {
        let _ = writeln!(
            std::io::stderr(),
            "argani: {AGENT_SESSION} is not valid and is ignored"
        );
    }
}

/// The answer and the event of an internal error. `location` is a source line of Argani; nothing
/// of the input goes into any of them (FR-QAS-027).
pub fn internal_error(
    home: Option<&ArganiHome>,
    language: Language,
    name: &str,
    location: &str,
    now: SystemTime,
) -> Answer {
    let _ = writeln!(std::io::stderr(), "argani: internal error at {location}");
    let target = env!("ARGANI_TARGET");
    let version = env!("CARGO_PKG_VERSION");
    if let Some(home) = home {
        let envelope = Envelope {
            event: "internal-error",
            source: Source::Binary,
            session: None,
            project: None,
            task: None,
        };
        let fields = Map::from_iter(
            [
                ("version", version),
                ("target", target),
                ("subcommand", name),
                ("location", location),
            ]
            .map(|(field, value)| (field.to_owned(), json!(value))),
        );
        // The message is shown also when the event log cannot be written (FR-BRD-016).
        if let Err(error) = home.write_event(now, &envelope, fields) {
            let events = home.events_folder();
            let _ = writeln!(
                std::io::stderr(),
                "argani: the event log in {:?} cannot be written: {error}",
                events
            );
        }
    }
    let values = [
        ("version", version),
        ("target", target),
        ("subcommand", name),
    ];
    Answer::report(language, key::INTERNAL_ERROR, Role::Cause, &values)
}

impl Call {
    pub fn new(home: ArganiHome, matched: Matched) -> Self {
        Self {
            language: language_of(&home, matched.directory()),
            name: matched.name(),
            home,
            matched,
        }
    }

    pub fn usage(&self) -> Answer {
        report::usage(self.language, &self.matched)
    }

    /// What stopped the action.
    pub fn failed(&self, error: &home::Error) -> Answer {
        report::core(self.language, error, Some(&self.home), &self.name)
    }

    /// Answers and data files hold paths of the home as text, so every subcommand but `hook`
    /// refuses a home whose path is not UTF-8.
    pub fn check_path(&self) -> Result<(), Answer> {
        if self.home.root().to_str().is_some() {
            return Ok(());
        }
        Err(self.failed(&home::Error::Io {
            path: self.home.root().to_owned(),
            source: std::io::ErrorKind::InvalidData.into(),
        }))
    }

    pub fn check_home(&self) -> Result<(), Answer> {
        self.home
            .check()
            .map(drop)
            .map_err(|error| self.failed(&error))
    }

    /// `office stop` and `bin uninstall` also run on a home whose data cannot be used
    /// (FR-BRD-001, FR-BRD-024), but not on one that is no folder.
    pub fn check_home_folder(&self) -> Result<(), Answer> {
        match self.home.check() {
            Ok(_)
            | Err(
                home::Error::HomeFileInvalid { .. }
                | home::Error::HomeSchemaNewer { .. }
                | home::Error::HomeLegacyData { .. },
            ) => Ok(()),
            Err(error) => Err(self.failed(&error)),
        }
    }

    /// The text of the human, which only a skill sends; empty without `--from-skill`, when
    /// standard input is not read.
    pub fn text(&self, from_skill: bool) -> Result<String, Answer> {
        if !from_skill {
            return Ok(String::new());
        }
        let bytes = input::standard_input().map_err(|refusal| self.refused(refusal))?;
        input::text(bytes).ok_or_else(|| self.usage())
    }

    /// Refuses a text action that got no text.
    pub fn required_text(&self, from_skill: bool) -> Result<(), Answer> {
        match self.text(from_skill)?.as_str() {
            "" => Err(self.usage()),
            _ => Ok(()),
        }
    }

    /// The input of an Agent: the file of `--input-file`, or else standard input. It must hold
    /// something.
    pub fn input(&self, argument: &InputFile) -> Result<String, Answer> {
        let bytes = match &argument.input_file {
            Some(path) => input::input_file(path),
            None => input::standard_input(),
        };
        bytes
            .map_err(|refusal| self.refused(refusal))
            .and_then(|bytes| input::text(bytes).ok_or_else(|| self.usage()))
            .and_then(|text| {
                let empty = text.trim().is_empty();
                (!empty).then_some(text).ok_or_else(|| self.usage())
            })
    }

    fn refused(&self, refusal: input::Refusal) -> Answer {
        match refusal {
            input::Refusal::Invalid => self.usage(),
            input::Refusal::Failed(error) => self.failed(&error),
        }
    }

    /// Finds the task of `argument` by code or slug, and takes over the language of its messages.
    pub fn task(&mut self, argument: &TaskArgument) -> Result<FoundTask, Answer> {
        let directory = match &argument.directory.dir {
            Some(directory) => directory.clone(),
            None => std::env::current_dir().unwrap_or_default(),
        };
        let session = self.home.resolve(&directory);
        let session = match session {
            Ok(found) => Some(found.project),
            // A slug names a task only inside a project.
            Err(error) if TaskCode::parse(&argument.task).is_none() => {
                return Err(self.failed(&error));
            }
            Err(_) => None,
        };
        let found = self
            .home
            .find_task(&argument.task, session.as_deref())
            .map_err(|error| self.failed(&error))?;
        self.language = task_language(&self.home, &found);
        Ok(found)
    }

    /// The answer of a subcommand whose action is not built.
    #[track_caller]
    pub fn not_built(&self) -> Answer {
        let caller = Location::caller();
        let location = format!("{}:{}", caller.file(), caller.line());
        internal_error(
            Some(&self.home),
            self.language,
            &self.name,
            &location,
            clock::now(),
        )
    }
}
