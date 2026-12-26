//! How long a task has been worked on and whether that passed its limit (FR-BRD-015). Computed
//! from the history and the claim; nothing of it is stored except the `time-limit-exceeded` mark.

#[cfg(test)]
mod tests;

use std::path::Path;
use std::time::{Duration, SystemTime};

use argani_platform::lock::LockGuard;

use super::claim::Claim;
use crate::home::{
    ClaimAction, Column, Entry, Event, History, Project, Result, Risk, Timestamp, limit_duration,
};

type Span = (Timestamp, Timestamp);

/// The time from the first `build-started` to the first `Done`, or to `now`, without the time
/// in Needs human and without the time that no session held the task. `last_activity` is the one
/// of the claim file, when there is one that can be read.
pub fn time_used(entries: &[Entry], last_activity: Option<Timestamp>, now: SystemTime) -> Duration {
    let Some(start) = entries
        .iter()
        .find(|entry| entry.event == Event::BuildStarted)
        .map(|entry| entry.ts)
    else {
        return Duration::ZERO;
    };
    let column = |entry: &Entry| match entry.event {
        Event::Stage { column, .. } => Some((column, entry.ts)),
        _ => None,
    };
    let end = entries
        .iter()
        .filter_map(column)
        .find(|(column, ts)| *column == Column::Done && *ts >= start)
        .map_or_else(|| now.into(), |(_, ts)| ts);
    let mut paused = unclaimed(entries, last_activity, now.into(), end);
    let mut waiting = None;
    for (column, ts) in entries.iter().filter_map(column) {
        if column == Column::NeedsHuman {
            waiting.get_or_insert(ts);
        } else if let Some(from) = waiting.take() {
            paused.push((from, ts));
        }
    }
    paused.extend(waiting.map(|from| (from, end)));
    paused.sort();
    // Every part that two spans share counts once.
    let mut worked = Duration::ZERO;
    let mut reached = start;
    for (from, to) in paused.into_iter().chain([(end, end)]) {
        let from = from.min(end);
        if from > reached {
            worked += from
                .time()
                .duration_since(reached.time())
                .unwrap_or_default();
        }
        // A clock that went back inside a pause must not move `reached` back.
        reached = reached.max(from).max(to);
    }
    worked
}

/// From a release, or from the moment a claim lapsed, to the next time the task was taken. A claim
/// whose file is lost or damaged lapses as if the last entry before that was its last activity.
fn unclaimed(
    entries: &[Entry],
    last_activity: Option<Timestamp>,
    now: Timestamp,
    end: Timestamp,
) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut since = None;
    let mut held = false;
    let mut last_entry = None;
    for entry in entries {
        let before = last_entry.replace(entry.ts);
        let Event::Claim {
            action, previous, ..
        } = &entry.event
        else {
            continue;
        };
        let releases = *action == ClaimAction::Release;
        // Only a lost claim is taken again without naming the one before; a release names none.
        let lost = before.filter(|_| held && !releases);
        let lapsed = previous
            .as_ref()
            .map(|previous| previous.previous_last_activity_at)
            .or(lost)
            .map(Claim::lapse_after)
            .filter(|lapsed| *lapsed < entry.ts);
        if releases {
            since = since.or(lapsed).or(Some(entry.ts));
        } else if let Some(from) = since.take().or(lapsed) {
            spans.push((from, entry.ts));
        }
        held = !releases;
    }
    let current = last_activity
        .or(last_entry.filter(|_| held))
        .map(Claim::lapse_after)
        .filter(|lapsed| *lapsed < now);
    spans.extend(since.or(current).map(|from| (from, end)));
    spans
}

/// The limit in minutes: the last change in `time-limit.md`, else the one of the project for the
/// risk of the approved intent. `None` while the intent is not approved.
pub fn limit_minutes(
    time_limit_file: Option<&str>,
    project: &Project,
    approved_risk: Option<Risk>,
) -> Option<u64> {
    let changed = time_limit_file.and_then(|content| {
        // One section per change; only its first `To:` line is the value, the reason is free text.
        content.rsplit("\n## ").find_map(|section| {
            let to = section.lines().find_map(|line| line.strip_prefix("To: "))?;
            limit_duration(to.trim())
        })
    });
    changed.or_else(|| approved_risk.map(|risk| project.time_limit_minutes(risk)))
}

fn marked(entries: &[Entry], limit: u64) -> bool {
    entries.iter().any(|entry| {
        matches!(entry.event, Event::TimeLimitExceeded { limit_minutes, .. } if limit_minutes == limit)
    })
}

/// The mark is there for this limit, or the used time is past it.
pub fn is_exceeded(entries: &[Entry], used: Duration, limit: u64) -> bool {
    marked(entries, limit) || used > Duration::from_secs(limit.saturating_mul(60))
}

/// Adds `time-limit-exceeded` the first time the used time is past this limit; `true` when it
/// was added now. The guard is the task lock.
pub fn record_exceeded(
    folder: &Path,
    task_lock: &LockGuard<'_>,
    now: SystemTime,
    used: Duration,
    limit: u64,
) -> Result<bool> {
    let history = History::read(folder)?;
    let new = !marked(&history.entries, limit) && is_exceeded(&[], used, limit);
    if new {
        let event = Event::TimeLimitExceeded {
            limit_minutes: limit,
            used_minutes: used.as_secs() / 60,
        };
        History::append(folder, task_lock, now, event)?;
    }
    Ok(new)
}
