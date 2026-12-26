//! The agent runs of a claim and their records in the history (FR-BRD-014). The hooks only write
//! event log lines; the report of the orchestrator is the only writer of a `run` entry.

#[cfg(test)]
mod tests;

use std::time::SystemTime;

use argani_messages::key;
use serde_json::{Map, Value};

use super::claim::{RunningAgent, TaskClaim};
use crate::home::{
    AgentRun, ClaimAction, Error, Event, History, Outcome, Result, RunRecord, Step, Timestamp,
    Tokens,
};

/// A step may return one run this often without a report.
const MAXIMUM_RETURNS: u32 = 3;
const AGENT_STOP: &str = "agent-stop";

impl History {
    /// The `run` entry of a run number.
    pub(super) fn run_record(&self, number: u32) -> Option<&RunRecord> {
        self.entries.iter().find_map(|entry| match &entry.event {
            Event::Run(record) if record.run.run == number => Some(record.as_ref()),
            _ => None,
        })
    }

    fn last_run_number(&self) -> u32 {
        let numbers = self.entries.iter().filter_map(|entry| match &entry.event {
            Event::Run(record) => Some(record.run.run),
            _ => None,
        });
        numbers.max().unwrap_or(0)
    }
}

/// The run that a step "run this agent" names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReturnedRun {
    pub run: u32,
    pub return_count: u32,
}

/// What a final report did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Report {
    /// `skipped_lines` counts the damaged event log lines (`data-line-skipped`).
    Recorded { skipped_lines: usize },
    /// Nothing is written for a second report.
    AlreadyRecorded,
    /// Nothing is written for a run that was given up; the caller warns.
    Abandoned,
    /// No run of this number is running.
    NotRunning,
}

impl TaskClaim<'_> {
    /// Returns the run of this step: the running one, or a new one with the next number.
    pub fn start_run(
        &self,
        now: SystemTime,
        session: &str,
        step: Step,
        model: Option<String>,
        write: Vec<String>,
    ) -> Result<ReturnedRun> {
        let mut claim = self.held_by(now, session)?;
        let history = self.history()?;
        // A recorded run is left here only by a stop between the history and the claim file.
        claim
            .running_agents
            .retain(|agent| history.run_record(agent.run.run).is_none());
        let running = claim
            .running_agents
            .iter_mut()
            .find(|agent| agent.run.step.is_same_as(&step));
        let returned = if let Some(agent) = running {
            if agent.return_count >= MAXIMUM_RETURNS {
                return Err(Error::SubagentLimitReached {
                    run: agent.run.run,
                    count: agent.return_count,
                });
            }
            agent.return_count += 1;
            ReturnedRun {
                run: agent.run.run,
                return_count: agent.return_count,
            }
        } else {
            let numbers = claim.running_agents.iter().map(|agent| agent.run.run);
            let last = numbers
                .chain([
                    history.last_run_number(),
                    self.lost_run_number(now, &history),
                ])
                .max()
                .unwrap_or(0);
            let run = last.saturating_add(1);
            claim.running_agents.push(RunningAgent {
                run: AgentRun {
                    run,
                    step,
                    model,
                    started_at: now.into(),
                },
                return_count: 1,
                write,
                unknown: Map::new(),
            });
            ReturnedRun {
                run,
                return_count: 1,
            }
        };
        self.save(&claim).map(|()| returned)
    }

    /// The final report of run `number`: copies the tokens from the last `agent-stop` line of the
    /// run into one `run` entry. A lapsed claim stays lapsed.
    pub fn report_run(
        &self,
        now: SystemTime,
        session: &str,
        number: u32,
        invocation_failed: bool,
    ) -> Result<Report> {
        let history = self.history()?;
        if let Some(record) = history.run_record(number) {
            return Ok(match record.outcome {
                Outcome::Ended => Report::AlreadyRecorded,
                Outcome::Abandoned => Report::Abandoned,
            });
        }
        let Some(mut claim) = self.load()?.0 else {
            return Ok(Report::NotRunning);
        };
        if claim.session != session {
            return Err(self.refusal(&history, session, &claim));
        }
        let found = claim
            .running_agents
            .iter()
            .position(|agent| agent.run.run == number);
        let Some(index) = found else {
            return Ok(Report::NotRunning);
        };
        let agent = claim.running_agents.remove(index).run;
        let started = agent.started_at;
        let (events, skipped_lines) = self.home.events_between(started.time(), now);
        let code = self.code.to_string();
        // A run that waits for a background command stops more than once; the tokens of a line
        // are cumulative, so the last line counts and nothing is added up.
        let stop = events.iter().rev().find(|event| {
            let field = |name| event.fields.get(name);
            event.event == AGENT_STOP
                && event.ts >= started
                && field("project").and_then(Value::as_str) == Some(&self.project)
                && field("task").and_then(Value::as_str) == Some(&code)
                && field("run").and_then(Value::as_u64) == Some(number.into())
        });
        let ended: Timestamp = stop.map_or_else(
            || now.into(),
            |event| {
                let own = event.fields.get("endedAt");
                own.and_then(|at| serde_json::from_value(at.clone()).ok())
                    .unwrap_or(event.ts)
            },
        );
        let tokens: Option<Tokens> = stop
            .and_then(|event| event.fields.get("tokens"))
            .and_then(|tokens| serde_json::from_value(tokens.clone()).ok());
        let duration = ended.time().duration_since(started.time());
        let record = RunRecord {
            run: agent,
            session: claim.session.clone(),
            ended_at: Some(ended),
            duration_ms: Some(
                u64::try_from(duration.unwrap_or_default().as_millis()).unwrap_or(u64::MAX),
            ),
            tokens,
            outcome: Outcome::Ended,
            invocation_failed,
        };
        self.append(now, Event::Run(Box::new(record)))?;
        claim.stop_waiting();
        if claim.is_held(now) {
            claim.last_activity_at = now.into();
        }
        self.save(&claim)
            .map(|()| Report::Recorded { skipped_lines })
    }

    /// Gives up the runs that started before `revision` of the task.
    pub fn abandon_outdated(&self, now: SystemTime, session: &str, revision: u32) -> Result<()> {
        let mut claim = self.held_by(now, session)?;
        let history = self.history()?;
        self.abandon(&mut claim, &history, now, |agent| {
            agent.run.step.revision < revision
        })?;
        self.save(&claim)
    }

    /// The highest run number that only the event log knows. A claim file was lost when an
    /// `acquire` without a previous claim follows any `claim` entry but a `release`, or when a
    /// release noted that it could not read the file.
    fn lost_run_number(&self, now: SystemTime, history: &History) -> u32 {
        let mut last_action = None;
        let mut before: Timestamp = now.into();
        for entry in &history.entries {
            let lost = match &entry.event {
                Event::Claim {
                    action, previous, ..
                } => {
                    let after = last_action.replace(*action);
                    *action == ClaimAction::Acquire
                        && previous.is_none()
                        && after.is_some_and(|last| last != ClaimAction::Release)
                }
                Event::Notice { key, .. } => key == key::TASK_DATA_INVALID.name(),
                _ => false,
            };
            if lost {
                return self.logged_run_number(before.time(), now);
            }
            before = entry.ts;
        }
        0
    }

    /// The highest run number of this task in the event log from `since` on.
    fn logged_run_number(&self, since: SystemTime, now: SystemTime) -> u32 {
        let code = self.code.to_string();
        let (events, _) = self.home.events_between(since, now);
        let numbers = events.iter().filter_map(|event| {
            let field = |name| event.fields.get(name).and_then(Value::as_str);
            let own = field("project") == Some(&self.project) && field("task") == Some(&code);
            let run = event.fields.get("run").and_then(Value::as_u64);
            run.filter(|_| own).and_then(|run| u32::try_from(run).ok())
        });
        numbers.max().unwrap_or(0)
    }
}
