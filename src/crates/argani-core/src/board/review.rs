//! The scopes of the last review round (FR-BRD-026).

use std::time::SystemTime;

use serde::Serialize;
use serde_json::{Value, json};

use super::Warning;
use super::metrics::milliseconds;
use super::task::text;
use crate::checker::{reading, records, round_file};
use crate::factory::Claim;
use crate::home::{Entry, Event, Project, Step, TaskSnapshot, Timestamp};
use crate::stage::review_verdict;

const DEFAULT_REVIEWER: &str = "argani:reviewer";
const REVIEWER_ROLE: &str = "reviewer";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum ReviewStatus {
    Waiting,
    Running,
    Done,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scope {
    pub scope: String,
    pub reviewer: String,
    pub status: ReviewStatus,
    pub started_at: Option<Timestamp>,
    pub running_milliseconds: Option<u64>,
    pub verdict: Option<&'static str>,
    pub important: Option<usize>,
    pub nit: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Review {
    pub round: u32,
    pub scopes: Vec<Scope>,
}

/// The review of the last round and the warnings of its files; `None` without a round.
pub(super) fn read(
    snapshot: &TaskSnapshot,
    project: Option<&Project>,
    claim: &Option<Claim>,
    entries: &[Entry],
    revision: u32,
    now: SystemTime,
) -> Option<(Review, Vec<Warning>)> {
    let round = snapshot
        .files
        .keys()
        .filter_map(|name| Some(round_file(name)?.0))
        .max()?;
    let listed = text(snapshot, &format!("review/round-{round}/checklists.md"));
    let mut warnings = Vec::new();
    let scopes = reading::checklists(listed, round)
        .unwrap_or_default()
        .into_iter()
        .map(|scope| {
            let name = format!("review/round-{round}/review-{scope}.md");
            let verdict =
                project.and_then(|project| review_verdict(&snapshot.files, project, round, scope));
            // Without a readable configuration no verdict can be judged.
            if verdict.is_none() && project.is_some() && snapshot.files.contains_key(&name) {
                warnings.push(Warning::new("review-file-invalid", json!(name)));
            }
            let same = |step: &Step| {
                step.role == REVIEWER_ROLE
                    && step.scope.as_deref() == Some(scope)
                    && step.round == Some(round)
                    && step.revision == revision
            };
            let running = claim
                .as_ref()
                .filter(|claim| claim.is_held(now))
                .and_then(|claim| {
                    let agents = claim.running_agents.iter();
                    agents.map(|agent| &agent.run).rfind(|run| same(&run.step))
                })
                .map(|run| run.started_at);
            let (status, started_at) = match (verdict, running) {
                (Some(_), _) => {
                    let ran = entries.iter().rev().find_map(|entry| match &entry.event {
                        Event::Run(record) if same(&record.run.step) => Some(record.run.started_at),
                        _ => None,
                    });
                    (ReviewStatus::Done, ran)
                }
                (None, Some(started)) => (ReviewStatus::Running, Some(started)),
                (None, None) => (ReviewStatus::Waiting, None),
            };
            let findings =
                verdict.map(|_| records::severities(&reading::findings(text(snapshot, &name))));
            let reviewer = project
                .and_then(|project| project.setting("reviewers"))
                .and_then(|reviewers| reviewers.get(scope)?.get("agent"))
                .and_then(Value::as_str)
                .unwrap_or(DEFAULT_REVIEWER);
            Scope {
                scope: scope.to_owned(),
                reviewer: reviewer.to_owned(),
                status,
                started_at,
                running_milliseconds: running
                    .filter(|_| status == ReviewStatus::Running)
                    .map(|started| milliseconds(started.time(), now)),
                verdict,
                important: findings.map(|(important, _)| important),
                nit: findings.map(|(_, nit)| nit),
            }
        })
        .collect();
    Some((Review { round, scopes }, warnings))
}
