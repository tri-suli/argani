//! The measures of one task (FR-BRD-019), from the recorded data only.

use std::collections::BTreeMap;
use std::time::SystemTime;

use serde::Serialize;
use serde_json::json;

use super::Warning;
use super::task::{StageEntry, text};
use crate::checker::{reading, records, round_file};
use crate::home::{Column, Entry, Event, Outcome, RunResult, TaskSnapshot, Timestamp, Tokens};

/// How long the task was in the column of one `stage` entry.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Duration {
    pub column: Column,
    pub milliseconds: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Metrics {
    pub needs_human_count: usize,
    pub needs_human_milliseconds: u64,
    pub needs_human_by_reason: BTreeMap<String, usize>,
    pub acceptance_criteria: Option<usize>,
    pub human_action_criteria: usize,
    pub review_rounds: u32,
    pub agent_runs: usize,
    pub agent_failed_runs: usize,
    pub agent_milliseconds: u64,
    pub tokens: Option<Tokens>,
    pub active_milliseconds: u64,
    pub fix_tasks: usize,
    pub follow_up_tasks: usize,
}

/// 0 when the clock went back.
pub(super) fn milliseconds(from: SystemTime, to: SystemTime) -> u64 {
    let span = to.duration_since(from).unwrap_or_default();
    u64::try_from(span.as_millis()).unwrap_or(u64::MAX)
}

/// One per `stage` entry, up to the next one; the last one runs to `now` unless it is Done.
pub(super) fn durations(history: &[StageEntry], now: SystemTime) -> Vec<Duration> {
    let now = Timestamp::from(now);
    history
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            let open_end = if entry.column == Column::Done {
                entry.ts
            } else {
                now
            };
            let end = history.get(index + 1).map_or(open_end, |next| next.ts);
            Duration {
                column: entry.column,
                milliseconds: milliseconds(entry.ts.time(), end.time()),
            }
        })
        .collect()
}

/// The visits of `needs-human.md` and of its archives in `revisions/`.
fn visits(
    snapshot: &TaskSnapshot,
    now: SystemTime,
    metrics: &mut Metrics,
    warnings: &mut Vec<Warning>,
) {
    let now = Timestamp::from(now);
    for name in snapshot.files.keys() {
        let folder = match name.strip_suffix("needs-human.md") {
            Some("") => "",
            Some(folder) if folder.starts_with("revisions/") && folder.ends_with('/') => folder,
            _ => continue,
        };
        let revised = records::revision_date(text(snapshot, &format!("{folder}revise-note.md")));
        for visit in reading::visits(text(snapshot, name)) {
            metrics.needs_human_count += 1;
            *metrics
                .needs_human_by_reason
                .entry(visit.reason)
                .or_default() += 1;
            let end = if visit.answered {
                Timestamp::parse(&visit.answered_at)
            } else if visit.superseded {
                revised.as_deref().and_then(Timestamp::parse)
            } else {
                Some(now)
            };
            match Timestamp::parse(&visit.asked).zip(end) {
                Some((asked, end)) => {
                    metrics.needs_human_milliseconds += milliseconds(asked.time(), end.time());
                }
                None => {
                    let detail = json!(format!("{name}: Visit {}", visit.number));
                    warnings.push(Warning::new("needs-human-time-invalid", detail));
                }
            }
        }
    }
}

/// The largest round, plus the largest round of each archive.
fn review_rounds(snapshot: &TaskSnapshot) -> u32 {
    let mut largest: BTreeMap<&str, u32> = BTreeMap::new();
    for name in snapshot.files.keys() {
        let (archive, rest) = match name.find("review/round-") {
            Some(at) => name.split_at(at),
            None => continue,
        };
        if (archive.is_empty() || archive.starts_with("revisions/"))
            && let Some((round, _)) = round_file(rest)
        {
            let found = largest.entry(archive).or_default();
            *found = (*found).max(round);
        }
    }
    largest
        .values()
        .fold(0, |sum, round| sum.saturating_add(*round))
}

fn add(total: Option<Tokens>, more: Tokens) -> Tokens {
    let total = total.unwrap_or(Tokens {
        input: 0,
        output: 0,
        cache_creation: 0,
        cache_read: 0,
        total: 0,
    });
    Tokens {
        input: total.input.saturating_add(more.input),
        output: total.output.saturating_add(more.output),
        cache_creation: total.cache_creation.saturating_add(more.cache_creation),
        cache_read: total.cache_read.saturating_add(more.cache_read),
        total: total.total.saturating_add(more.total),
    }
}

/// Everything but the counts of linked tasks, which the other tasks of the project give.
pub(super) fn read(
    snapshot: &TaskSnapshot,
    entries: &[Entry],
    durations: &[Duration],
    now: SystemTime,
    warnings: &mut Vec<Warning>,
) -> Metrics {
    let mut metrics = Metrics {
        acceptance_criteria: records::criteria_count(text(snapshot, "intent.md")),
        human_action_criteria: records::human_action_count(text(snapshot, "verification.md")),
        review_rounds: review_rounds(snapshot),
        active_milliseconds: durations
            .iter()
            .filter(|duration| !matches!(duration.column, Column::NeedsHuman | Column::Done))
            .map(|duration| duration.milliseconds)
            .fold(0, u64::saturating_add),
        ..Metrics::default()
    };
    visits(snapshot, now, &mut metrics, warnings);
    for entry in entries {
        match &entry.event {
            Event::Run(record) => {
                if record.outcome == Outcome::Ended {
                    metrics.agent_runs += 1;
                    let ran = record.duration_ms.unwrap_or(0);
                    metrics.agent_milliseconds = metrics.agent_milliseconds.saturating_add(ran);
                }
                if let Some(tokens) = record.tokens {
                    metrics.tokens = Some(add(metrics.tokens, tokens));
                }
            }
            Event::RunResult {
                result: RunResult::Failed,
                ..
            } => metrics.agent_failed_runs += 1,
            _ => {}
        }
    }
    metrics
}
