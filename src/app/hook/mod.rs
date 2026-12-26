//! The hook module: reads the input of Claude Code, calls the core with neutral events, and
//! writes the decision. Every failure ends with exit code 0 (FR-ARC-012).

pub mod events;
mod input;
mod output;

use std::cell::{OnceCell, RefCell};
use std::io::{Read, Write};
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::SystemTime;

use argani_core::events::{
    EventTask, Part, input_task, record_hook_error, record_session_activity,
};
use argani_core::home::ArganiHome;
use argani_platform::clock;

pub use input::{Input, export_session, read_transcript};
pub use output::{reply, reply_to_read};

/// The event that only sets up the session: it records nothing, also on failure.
const SESSION_START: &str = "session-start";
const STOPPED: &str = "the hook stopped unexpectedly";

/// What every handler works with.
pub struct Context {
    /// The neutral name of the event.
    pub event: &'static str,
    /// `None` when `$ARGANI_HOME` is not usable.
    pub home: Option<ArganiHome>,
    pub user_home: Option<PathBuf>,
    /// The launcher of this package, `native/argani` next to `native/<target>/argani`.
    pub launcher: Option<PathBuf>,
    pub now: SystemTime,
    /// The task that the input of the agent names, once it is read.
    task: OnceCell<EventTask>,
    /// The failures that this call has told of.
    reported: RefCell<Vec<String>>,
}

/// Returns the line for standard output, if any.
pub type Handler = fn(&Context, &str) -> Option<String>;

impl Context {
    fn new(event: &'static str) -> Self {
        let user_home = std::env::var_os("HOME").map(PathBuf::from);
        let variable = std::env::var_os("ARGANI_HOME");
        let home = ArganiHome::locate(variable.as_deref(), user_home.as_deref()).ok();
        if home.is_none() && event != SESSION_START {
            diagnose("ARGANI_HOME is not usable");
        }
        let launcher = std::env::current_exe()
            .ok()
            .and_then(|binary| Some(binary.parent()?.parent()?.join("argani")));
        Self {
            event,
            home,
            user_home,
            launcher,
            now: clock::now(),
            task: OnceCell::new(),
            reported: RefCell::default(),
        }
    }

    /// The input, or `None` after recording that it cannot be used (FR-HOK-001).
    pub fn input<T>(
        &self,
        raw: &str,
        read: impl FnOnce(&Input) -> Option<T>,
    ) -> Option<(Input, T)> {
        let found = Input::parse(raw).and_then(|input| read(&input).map(|fields| (input, fields)));
        if found.is_none() {
            let session = input::session_of(raw);
            self.failed(session.as_deref(), None, "the hook input cannot be read");
        }
        found
    }

    /// A failure of what the event is for: judging for the three events before a tool, and
    /// recording for the others.
    pub fn failed(&self, session: Option<&str>, task: Option<&EventTask>, message: &str) {
        let part = if self.event.starts_with("before-") {
            Part::Guard
        } else {
            Part::Recorder
        };
        self.report(session, task, part, message);
    }

    /// Names the task of later `hook-error` events (PRD-06 section 10.6).
    pub fn name_task(&self, input: &str) {
        if let Some(task) = self.home.as_ref().and_then(|home| input_task(home, input)) {
            let _ = self.task.set(task);
        }
    }

    /// A guard that stopped. A refusal tells of the failure itself; without one, only a
    /// `hook-error` does.
    pub fn guard_stopped(&self, session: Option<&str>, refused: bool) {
        if refused {
            diagnose(STOPPED);
        } else {
            self.failed(session, None, STOPPED);
        }
    }

    /// One line on standard error, and a `hook-error` event where one can be written.
    fn report(&self, session: Option<&str>, task: Option<&EventTask>, part: Part, message: &str) {
        if !self.is_first(message) {
            return;
        }
        let task = task.or_else(|| self.task.get());
        let unlogged = self.home.as_ref().is_some_and(|home| {
            self.event != SESSION_START
                && record_hook_error(home, self.now, session, task, self.event, part, message)
                    .is_err()
        });
        if unlogged {
            diagnose(&format!("{message}; the event log cannot be written"));
        } else {
            diagnose(message);
        }
    }

    /// Whether `message` was not told yet in this call.
    fn is_first(&self, message: &str) -> bool {
        let mut reported = self.reported.borrow_mut();
        let first = !reported.iter().any(|told| told == message);
        if first {
            reported.push(message.to_owned());
        }
        first
    }

    /// Runs what records something. It never changes the decision that was made.
    pub fn record(
        &self,
        session: Option<&str>,
        action: impl FnOnce(&ArganiHome) -> std::io::Result<()>,
    ) {
        let Some(home) = &self.home else {
            return;
        };
        let outcome = contained(
            || Err(std::io::Error::other("the recorder stopped")),
            || action(home),
        );
        if let Err(error) = outcome {
            self.report(session, None, Part::Recorder, &error.to_string());
        }
    }

    /// Keeps the claims of the session alive (FR-HOK-013). Called last: what it tells is not
    /// recorded as an event, and the same message is not told again.
    pub fn record_activity(&self, session: Option<&str>) {
        if let Some(session) = session {
            self.record(Some(session), |home| {
                // Only standard error: an event for each hook call of every session would flood
                // the event log. The board shows an unreadable claim of a task that has a folder.
                if let Some(unreadable) = record_session_activity(home, self.now, session)?
                    && self.is_first(&unreadable.to_string())
                {
                    diagnose(&unreadable.to_string());
                }
                Ok(())
            });
        }
    }
}

/// Writes `argani hook: <message>` to standard error.
fn diagnose(message: &str) {
    // A closed standard error must not end the hook with a panic.
    let _ = writeln!(std::io::stderr(), "argani hook: {message}");
}

/// The result of `run`, or of `fallback`, which tells of the failure, when it panics.
pub fn contained<T>(fallback: impl FnOnce() -> T, run: impl FnOnce() -> T) -> T {
    panic::catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| fallback())
}

pub fn run(event: &'static str, handler: Handler) -> ExitCode {
    // The default report of a panic has several lines; `contained` writes one.
    panic::set_hook(Box::new(|_| {}));
    let context = Context::new(event);
    let mut bytes = Vec::new();
    // What could not be read is missing from the input, which then cannot be parsed.
    let _ = std::io::stdin().read_to_end(&mut bytes);
    let raw = match String::from_utf8(bytes) {
        Ok(raw) => raw,
        Err(error) => {
            let session = input::session_of(&String::from_utf8_lossy(error.as_bytes()));
            context.failed(session.as_deref(), None, "the hook input cannot be read");
            return ExitCode::SUCCESS;
        }
    };
    let line = contained(
        || {
            let session = input::session_of(&raw);
            context.failed(
                session.as_deref(),
                None,
                "the hook stopped before it knew its target",
            );
            None
        },
        || handler(&context, &raw),
    );
    if let Some(line) = line {
        let _ = writeln!(std::io::stdout(), "{line}");
    }
    ExitCode::SUCCESS
}
