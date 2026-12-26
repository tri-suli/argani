//! The one path of every subcommand that writes a task (FR-ARC-004): the action with its holder
//! and locks, its warnings in the answer, and what it leaves for after the output.

use std::io::Write as _;

use argani_core::actions::{Actions, Error, Pending, Refusal};
use argani_core::home::{ArganiHome, FoundTask, History};
use argani_messages::{key, label};
use argani_platform::clock;
use argani_platform::lock::{ActionLocks, Holder};

use super::answer::Answer;
use super::call::Call;
use super::refusal::{self, Refused};

/// The work that runs once the answer is printed and no lock is held (FR-ARC-004 step 8).
pub struct Aftermath {
    home: ArganiHome,
    holder: Holder,
    pending: Pending,
}

impl Aftermath {
    /// A failure changes neither the answer nor the exit code.
    pub fn run(self) {
        let locks = ActionLocks::new(self.home.root());
        let actions = Actions {
            home: &self.home,
            locks: &locks,
            holder: &self.holder,
            clock: &clock::now,
            pending: self.pending,
        };
        if actions.after_output().is_err() {
            let _ = writeln!(std::io::stderr(), "argani: the event log cannot be cleaned");
        }
    }
}

/// Runs `act` on `task` and answers with `done`, or with what stopped it. `refused` names the
/// action in the messages of a refusal.
pub fn write<T>(
    call: &Call,
    task: &FoundTask,
    session: Option<&str>,
    refused: &Refused<'_>,
    act: impl FnOnce(&Actions<'_>) -> Result<T, Error>,
    done: impl FnOnce(T) -> Answer,
) -> Answer {
    let holder = Holder {
        pid: std::process::id(),
        action: call.name.clone(),
        task: Some(task.code.to_string()),
        session: session.map(str::to_owned),
        since: clock::rfc3339(clock::now()),
    };
    let locks = ActionLocks::new(call.home.root());
    let actions = Actions {
        home: &call.home,
        locks: &locks,
        holder: &holder,
        clock: &clock::now,
        pending: Pending::default(),
    };
    let mut answer = match act(&actions) {
        Ok(value) => done(value),
        Err(Error::Refused(Refusal::NoteMissing)) => call.usage(),
        Err(error) => refusal::answer(call, task, refused, error),
    };
    for warning in actions.take_warnings() {
        answer.messages.extend(call.failed(&warning).messages);
    }
    // A history that cannot be read has already stopped the action.
    let damaged = History::read(&task.folder).map_or(0, |history| history.skipped_lines);
    if damaged > 0 {
        let file = task.folder.join("history.jsonl").display().to_string();
        skipped_lines(call, &mut answer, damaged, &file);
    }
    let skipped = actions.skipped_lines();
    if skipped > 0 {
        let file = call.home.root().join("ledger.jsonl").display().to_string();
        skipped_lines(call, &mut answer, skipped, &file);
    }
    warn_of_filesystem(call, &mut answer);
    let pending = actions.pending;
    answer.aftermath = Some(Box::new(Aftermath {
        home: call.home.clone(),
        holder,
        pending,
    }));
    answer
}

fn skipped_lines(call: &Call, answer: &mut Answer, count: usize, file: &str) {
    let count = count.to_string();
    let values = [("count", count.as_str()), ("file", file)];
    answer.add(call.language, key::DATA_LINE_SKIPPED, &values);
}

/// The warning of FR-ARC-025, for a subcommand that has opened a lock file.
pub fn warn_of_filesystem(call: &Call, answer: &mut Answer) {
    let Some(found) = call.home.warning_of_this_filesystem() else {
        return;
    };
    let path = call.home.root().display().to_string();
    let kind = label(call.language, found.label(), &[]).unwrap_or_default();
    let values = [("path", path.as_str()), ("kind", &kind)];
    answer.add(call.language, key::HOME_FILESYSTEM_UNRELIABLE, &values);
}
