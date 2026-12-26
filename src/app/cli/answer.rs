//! What a subcommand says: the messages and data of its output, and how they are printed.

use std::io::Write;
use std::process::ExitCode;

use argani_messages::{Key, Language, cause_action, key, shown};
use serde_json::{Map, Value};

use super::result::{Message, ResultKind, Role, output_line, result_of};
use super::write::Aftermath;

pub struct Answer {
    pub result: ResultKind,
    pub messages: Vec<Message>,
    pub data: Map<String, Value>,
    /// The display form of the messages, for the three commands that a person types.
    shown: Vec<String>,
    /// What a write action left for after the output.
    pub aftermath: Option<Box<Aftermath>>,
}

impl Answer {
    pub fn new(result: ResultKind) -> Self {
        Self {
            result,
            messages: Vec::new(),
            data: Map::new(),
            shown: Vec::new(),
            aftermath: None,
        }
    }

    /// One catalog entry as the outcome.
    pub fn report(language: Language, message: Key, role: Role, values: &[(&str, &str)]) -> Self {
        let mut answer = Self::new(result_of(message, role));
        answer.add(language, message, values);
        answer
    }

    /// Adds a message without changing the result.
    pub fn add(&mut self, language: Language, message: Key, values: &[(&str, &str)]) {
        let Some((cause, action)) = cause_action(language, message, values) else {
            return;
        };
        let state = if self.result == ResultKind::Rejected {
            key::STATE_REFUSED
        } else {
            key::STATE_ERROR
        };
        self.shown.extend(shown(language, state, message, values));
        self.messages.push(Message {
            key: message,
            text: format!("{cause}\n{action}"),
        });
    }

    /// Writes the line of JSON, or the display form, and returns the exit code.
    pub fn print(&self, as_shown: bool) -> ExitCode {
        let text = if as_shown {
            Ok(self.shown.join("\n"))
        } else {
            output_line(self.result, &self.messages, &self.data)
        };
        match text {
            Ok(text) => emit(&format!("{text}\n"), self.result.exit_code()),
            Err(_) => ExitCode::from(ResultKind::InternalError.exit_code()),
        }
    }
}

/// Writes `text` to standard output and returns `exit`. Output that cannot be written is not a
/// success, and no panic.
pub fn emit(text: &str, exit: u8) -> ExitCode {
    let mut stdout = std::io::stdout().lock();
    match stdout
        .write_all(text.as_bytes())
        .and_then(|()| stdout.flush())
    {
        Ok(()) => ExitCode::from(exit),
        Err(_) => ExitCode::from(ResultKind::InternalError.exit_code()),
    }
}
