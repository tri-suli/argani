//! What the actions leave for after their output, with no lock of theirs held (FR-ARC-004 step
//! 8): the folders that were set aside, and the daily cleanup of the event log (FR-BRD-016).

use std::fs;
use std::path::PathBuf;

use argani_platform::lock::Lock;

use crate::events;
use crate::home::Timestamp;
use crate::ledger::{self, Entry};
use crate::snapshot;

use super::framework::{Actions, Result};

/// A folder to delete once no lock is held.
pub(super) enum Discarded {
    /// The `.trash-*` folders of a project.
    Trash(PathBuf),
    /// The work folder of a snapshot reservation that was released.
    Work(PathBuf),
}

impl Actions<'_> {
    /// The command line calls this after it has printed the output of its action, whether the
    /// action succeeded or not: a failed one may have set folders aside before it failed, and
    /// one that wrote nothing leaves nothing to do. It takes no lock that the action still
    /// holds. An error is one of the event log cleanup; it is reported without changing the
    /// outcome of the action, and the next first write of a day tries again.
    pub fn after_output(&self) -> Result<()> {
        for discarded in self.pending.discarded.take() {
            // Best effort: a later action finds what stays.
            match discarded {
                Discarded::Trash(project_folder) => snapshot::empty_trash(&project_folder),
                Discarded::Work(folder) => drop(fs::remove_dir_all(folder)),
            }
        }
        if self.pending.wrote.replace(false) {
            self.clean_event_log()?;
        }
        Ok(())
    }

    /// Once a UTC day, under the registry lock. A file is removed only after the ledger has its
    /// counts.
    fn clean_event_log(&self) -> Result<()> {
        let today = Timestamp::from(self.now()).date();
        let cleaned = || {
            let entries = ledger::read(self.home)?.entries;
            let last = entries.iter().rev().find_map(|entry| match entry {
                Entry::EventsCleanup { date, .. } => Some(date),
                _ => None,
            });
            Result::Ok(last == Some(&today))
        };
        if cleaned()? {
            return Ok(());
        }
        let lock = self.acquire(&Lock::Registry)?;
        if cleaned()? {
            return Ok(());
        }
        let removed = self
            .home
            .clean_event_log(&lock, self.now(), &mut |date, _| {
                let (found, damaged) = self.home.read_events(date)?;
                let counts = events::counts(&found, damaged);
                ledger::record_events_summary(self.home, date, counts, &lock).map(drop)
            })?;
        ledger::record_events_cleanup(self.home, &today, removed.len() as u64, &lock)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
