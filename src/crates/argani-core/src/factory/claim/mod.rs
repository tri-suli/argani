//! The claim of one task, `claims/<number>.json` (FR-BRD-013): one orchestrator session holds a
//! task, and the claim lapses by itself. Only the binary writes it, under the task lock.

mod activity;
#[cfg(test)]
mod tests;

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use argani_messages::key;
use argani_platform::file;
use argani_platform::lock::LockGuard;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::home::error::at;
use crate::home::{
    AgentRun, ArganiHome, ClaimAction, Error, Event, FoundTask, History, Outcome, PreparedTask,
    PreviousClaim, Result, RunRecord, TaskCode, Timestamp,
};

pub const CLAIM_SCHEMA_VERSION: u64 = 1;
/// A claim is held while its last activity is at most this old.
pub const CLAIM_HELD_FOR: Duration = Duration::from_secs(30 * 60);
/// How far ahead of the clock an activity may be before the claim counts as lapsed.
const AHEAD_TOLERANCE: Duration = Duration::from_secs(5 * 60);
/// A waiting action renews the claim every two seconds, so an older mark is a dead one.
const WAITING_FRESH_FOR: Duration = Duration::from_secs(10);
const CLAIM_SUFFIX: &str = "json";
const ACTIVITY_SUFFIX: &str = "activity.json";

/// An agent run that has not been reported yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunningAgent {
    #[serde(flatten)]
    pub run: AgentRun,
    /// How often a step returned this run without a final report.
    pub return_count: u32,
    /// The absolute paths of the task folder that the run may write.
    pub write: Vec<String>,
    /// Fields of a newer version, kept when the file is written again.
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Claim {
    pub schema_version: u64,
    /// The session of the orchestrator.
    pub session: String,
    /// The session of the CLI agent.
    pub agent_session: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project_dir: Option<String>,
    pub claimed_at: Timestamp,
    pub last_activity_at: Timestamp,
    pub hook_checked_at: Option<Timestamp>,
    pub waiting: bool,
    pub wait_until: Option<Timestamp>,
    pub running_agents: Vec<RunningAgent>,
    /// Fields of a newer version, kept when the file is written again.
    #[serde(flatten)]
    pub unknown: Map<String, Value>,
    /// `at` of the activity file, when it has the same CLI agent session.
    #[serde(skip)]
    pub activity_at: Option<Timestamp>,
}

impl Claim {
    pub fn last_activity(&self) -> Timestamp {
        self.activity_at
            .map_or(self.last_activity_at, |at| at.max(self.last_activity_at))
    }

    /// The one definition of a claim that is held, for the binary and the board.
    pub fn is_held(&self, now: SystemTime) -> bool {
        now.duration_since(self.last_activity().time()).map_or_else(
            |ahead| ahead.duration() <= AHEAD_TOLERANCE,
            |age| age <= CLAIM_HELD_FOR,
        )
    }

    /// The last activity lies too far in the future (`claim-clock-skew`).
    pub fn is_clock_skewed(&self, now: SystemTime) -> bool {
        self.last_activity()
            .time()
            .duration_since(now)
            .is_ok_and(|ahead| ahead > AHEAD_TOLERANCE)
    }

    /// The one definition of a waiting session, for the board and the answer action.
    pub fn is_waiting(&self, now: SystemTime) -> bool {
        self.is_held(now)
            && self.waiting
            && self.wait_until.is_some_and(|until| now <= until.time())
            && now
                .duration_since(self.last_activity_at.time())
                .map_or(true, |age| age <= WAITING_FRESH_FOR)
    }

    /// Where the check for `hook-error` starts from.
    pub fn hook_checked(&self) -> Timestamp {
        self.hook_checked_at.unwrap_or(self.claimed_at)
    }

    /// When a claim with this last activity lapses.
    pub(super) fn lapse_after(last_activity: Timestamp) -> Timestamp {
        (last_activity.time() + CLAIM_HELD_FOR).into()
    }

    pub(super) fn stop_waiting(&mut self) {
        self.waiting = false;
        self.wait_until = None;
    }
}

/// What is in the claim file of a task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ClaimFile {
    Absent,
    /// Not readable as a claim: it counts as absent (`task-data-invalid`).
    Damaged,
    /// Written by a newer version: it counts as held.
    Newer(u64),
    Present(Box<Claim>),
}

/// A new identity of an orchestrator session: 32 hexadecimal characters.
pub fn new_session() -> io::Result<String> {
    file::random_number()
        .and_then(|high| file::random_number().map(|low| format!("{high:016x}{low:016x}")))
}

impl ArganiHome {
    fn claims_folder(&self, project: &str) -> PathBuf {
        self.project_folder(project).join("claims")
    }

    pub fn claim_file(&self, project: &str, number: u64) -> PathBuf {
        self.claims_folder(project)
            .join(format!("{number}.{CLAIM_SUFFIX}"))
    }

    pub fn activity_file(&self, project: &str, number: u64) -> PathBuf {
        self.claims_folder(project)
            .join(format!("{number}.{ACTIVITY_SUFFIX}"))
    }

    /// Reads without a lock, with the activity that the hooks recorded.
    pub fn read_claim(&self, project: &str, number: u64) -> Result<ClaimFile> {
        let path = self.claim_file(project, number);
        let content = match fs::read(&path) {
            Ok(content) => content,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(ClaimFile::Absent),
            Err(error) => return Err(at(&path)(error)),
        };
        let Ok(value) = serde_json::from_slice::<Value>(&content) else {
            return Ok(ClaimFile::Damaged);
        };
        let version = value.get("schemaVersion").and_then(Value::as_u64);
        if let Some(found) = version.filter(|found| *found > CLAIM_SCHEMA_VERSION) {
            return Ok(ClaimFile::Newer(found));
        }
        let Ok(mut claim) = serde_json::from_value::<Claim>(value) else {
            return Ok(ClaimFile::Damaged);
        };
        for agent in &mut claim.running_agents {
            // The flattened `run` does not take its keys, so `unknown` holds them as well.
            let mut unknown = std::mem::take(&mut agent.unknown);
            let known = json!(agent);
            unknown.retain(|key, _| known.get(key).is_none());
            agent.unknown = unknown;
        }
        claim.activity_at = self.activity_of(&claim, project, number);
        Ok(ClaimFile::Present(Box::new(claim)))
    }

    /// Removes claim and activity files whose task has no folder. Best effort.
    pub(crate) fn remove_orphan_claims(&self, project: &str, tasks: &[u64]) {
        let Ok(entries) = fs::read_dir(self.claims_folder(project)) else {
            return;
        };
        for entry in entries.flatten() {
            let name = entry.file_name();
            let orphan = name
                .to_str()
                .and_then(|name| name.split_once('.'))
                .filter(|(_, suffix)| [CLAIM_SUFFIX, ACTIVITY_SUFFIX].contains(suffix))
                .and_then(|(number, _)| number.parse().ok())
                .is_some_and(|number| {
                    // A claim of a newer version stays; the activity file may go (PRD-05 section
                    // 10.2).
                    let newer =
                        || matches!(self.read_claim(project, number), Ok(ClaimFile::Newer(_)));
                    !tasks.contains(&number)
                        && !(entry.path() == self.claim_file(project, number) && newer())
                });
            if orphan {
                let _ = fs::remove_file(entry.path());
            }
        }
    }

    /// The claim of a task under its task lock.
    pub fn task_claim<'a>(
        &'a self,
        task: &FoundTask,
        task_lock: &'a LockGuard<'a>,
    ) -> TaskClaim<'a> {
        TaskClaim {
            home: self,
            folder: task.folder.clone(),
            project: task.project.clone(),
            code: task.code.clone(),
            lock: task_lock,
        }
    }
}

impl PreparedTask<'_> {
    /// The claim of a task that is not visible yet: the project lock is enough for it.
    pub fn claim(&self) -> TaskClaim<'_> {
        TaskClaim {
            home: self.tasks.home,
            folder: self.staging.clone(),
            project: self.tasks.project().name.clone(),
            code: self.code.clone(),
            lock: &self.tasks.lock,
        }
    }
}

/// What "start the factory" passes on.
#[derive(Clone, Debug, Default)]
pub struct StartRequest {
    pub agent_session: Option<String>,
    pub project_dir: Option<String>,
    pub takeover: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Started {
    pub claim: Claim,
    /// The claim file that was there could not be read (`task-data-invalid`).
    pub damaged: bool,
}

/// The session of an orchestrator: 32 lowercase hexadecimal digits.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SessionId(String);

impl SessionId {
    /// `None` when `text` does not have that form (`usage`).
    pub fn parse(text: &str) -> Option<Self> {
        let digit = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
        (text.len() == 32 && text.bytes().all(digit)).then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The changes of one claim. Every time is the one of the calling action.
pub struct TaskClaim<'a> {
    pub(super) home: &'a ArganiHome,
    pub(super) folder: PathBuf,
    pub(super) project: String,
    pub(super) code: TaskCode,
    pub(super) lock: &'a LockGuard<'a>,
}

/// The time of the takeover when the last thing that the history says about `session` is that
/// another session took its claim over.
fn taken_over(history: &History, session: &str) -> Option<Timestamp> {
    for entry in history.entries.iter().rev() {
        let Event::Claim {
            action,
            session: actor,
            previous,
        } = &entry.event
        else {
            continue;
        };
        if actor == session {
            return None;
        }
        if previous
            .as_ref()
            .is_some_and(|previous| previous.previous_session == session)
        {
            return (*action == ClaimAction::Takeover).then_some(entry.ts);
        }
    }
    None
}

fn last_claim_entry(history: &History) -> Option<(ClaimAction, &str)> {
    history
        .entries
        .iter()
        .rev()
        .find_map(|entry| match &entry.event {
            Event::Claim {
                action, session, ..
            } => Some((*action, session.as_str())),
            _ => None,
        })
}

impl TaskClaim<'_> {
    /// The claim, and whether the file is damaged. A newer file stops the action.
    pub(super) fn load(&self) -> Result<(Option<Claim>, bool)> {
        match self.home.read_claim(&self.project, self.code.number)? {
            ClaimFile::Absent => Ok((None, false)),
            ClaimFile::Damaged => Ok((None, true)),
            ClaimFile::Present(claim) => Ok((Some(*claim), false)),
            ClaimFile::Newer(found) => Err(Error::HomeSchemaNewer {
                file: self.home.claim_file(&self.project, self.code.number),
                found,
            }),
        }
    }

    pub(super) fn history(&self) -> Result<History> {
        History::read(&self.folder)
    }

    pub(super) fn append(&self, now: SystemTime, event: Event) -> Result<()> {
        History::append(&self.folder, self.lock, now, event)
    }

    pub(super) fn save(&self, claim: &Claim) -> Result<()> {
        let path = self.home.claim_file(&self.project, self.code.number);
        let folder = self.home.claims_folder(&self.project);
        file::create_directory(&folder)
            .and_then(|()| serde_json::to_vec(claim).map_err(io::Error::from))
            .and_then(|content| file::write_atomic(&path, &content, false))
            .map_err(at(&path))
    }

    /// Why `session` cannot have the claim that another session holds or took over.
    pub(super) fn refusal(&self, history: &History, session: &str, claim: &Claim) -> Error {
        let task = self.code.clone();
        match taken_over(history, session) {
            Some(time) => Error::TaskTakenOver { task, time },
            None => Error::TaskBusy {
                task,
                claimed_at: claim.claimed_at,
                last_activity: claim.last_activity(),
            },
        }
    }

    /// The claim that `session` holds now.
    pub(super) fn held_by(&self, now: SystemTime, session: &str) -> Result<Claim> {
        match self.load()?.0 {
            Some(claim) if claim.session == session && claim.is_held(now) => Ok(claim),
            Some(claim) if claim.session != session => {
                Err(self.refusal(&self.history()?, session, &claim))
            }
            _ => Err(Error::TaskNotClaimed {
                task: self.code.clone(),
            }),
        }
    }

    /// "Start the factory": reuses the claim of the same CLI agent session, refuses another
    /// session unless it takes over, and takes a claim that nobody holds.
    pub fn start(&self, now: SystemTime, request: &StartRequest) -> Result<Started> {
        let (old, damaged) = self.load()?;
        let history = self.history()?;
        let same = |claim: &Claim| {
            claim.agent_session.is_some() && claim.agent_session == request.agent_session
        };
        let claim = match old {
            Some(mut claim) if claim.is_held(now) && same(&claim) => {
                self.abandon(&mut claim, &history, now, |_| true)?;
                self.record_again(now, &claim.session, &history)?;
                claim.last_activity_at = now.into();
                claim.stop_waiting();
                claim.project_dir.clone_from(&request.project_dir);
                self.save(&claim).map(|()| claim)
            }
            Some(claim) if claim.is_held(now) && !request.takeover => {
                Err(self.refusal(&history, "", &claim))
            }
            old => {
                let held = old.as_ref().is_some_and(|claim| claim.is_held(now));
                let action = if held {
                    ClaimAction::Takeover
                } else {
                    ClaimAction::Acquire
                };
                // The same session getting its lapsed claim back keeps the point of the check.
                let checked = old
                    .as_ref()
                    .filter(|claim| !held && same(claim))
                    .map(Claim::hook_checked);
                new_session().map_err(at(&self.folder)).and_then(|session| {
                    let mut claim = self.new_claim(now, session);
                    claim.agent_session.clone_from(&request.agent_session);
                    claim.project_dir.clone_from(&request.project_dir);
                    claim.hook_checked_at = checked.or(claim.hook_checked_at);
                    self.take(now, action, claim, old, &history)
                })
            }
        };
        claim.map(|claim| Started { claim, damaged })
    }

    /// The check of a factory step of `session`: its held claim stays as it is, and a claim that
    /// nobody holds is taken again. `agent_session` is only compared, so that a forked CLI
    /// session is refused; "start the factory" alone writes it.
    pub fn resume(
        &self,
        now: SystemTime,
        session: &str,
        agent_session: Option<&str>,
    ) -> Result<Started> {
        let (old, damaged) = self.load()?;
        let history = self.history()?;
        // A forked CLI session keeps the orchestrator session, but has a session of its own.
        let forked = old.as_ref().filter(|claim| {
            let sessions = claim.agent_session.as_deref().zip(agent_session);
            claim.session == session && sessions.is_some_and(|(own, caller)| own != caller)
        });
        if let Some(claim) = forked {
            return Err(self.refusal(&history, session, claim));
        }
        let claim = match old {
            Some(claim) if claim.is_held(now) => {
                if claim.session != session {
                    return Err(self.refusal(&history, session, &claim));
                }
                self.record_again(now, session, &history)?;
                claim
            }
            old => {
                if let Some(time) = taken_over(&history, session) {
                    let task = self.code.clone();
                    return Err(Error::TaskTakenOver { task, time });
                }
                let mut claim = self.new_claim(now, session.to_owned());
                if let Some(own) = old.as_ref().filter(|old| old.session == session) {
                    claim.agent_session.clone_from(&own.agent_session);
                    claim.project_dir.clone_from(&own.project_dir);
                    claim.hook_checked_at = Some(own.hook_checked());
                }
                self.take(now, ClaimAction::Acquire, claim, old, &history)?
            }
        };
        Ok(Started { claim, damaged })
    }

    fn new_claim(&self, now: SystemTime, session: String) -> Claim {
        Claim {
            schema_version: CLAIM_SCHEMA_VERSION,
            session,
            agent_session: None,
            project_dir: None,
            claimed_at: now.into(),
            last_activity_at: now.into(),
            hook_checked_at: Some(now.into()),
            waiting: false,
            wait_until: None,
            running_agents: Vec::new(),
            unknown: Map::new(),
            activity_at: None,
        }
    }

    /// Writes the history of the end of `old`, the `claim` entry, and then the new claim file.
    fn take(
        &self,
        now: SystemTime,
        action: ClaimAction,
        claim: Claim,
        old: Option<Claim>,
        history: &History,
    ) -> Result<Claim> {
        let previous = match old {
            Some(mut old) => {
                self.abandon(&mut old, history, now, |_| true)?;
                Some(PreviousClaim {
                    previous_last_activity_at: old.last_activity(),
                    previous_session: old.session,
                })
            }
            None => None,
        };
        let event = Event::Claim {
            action,
            session: claim.session.clone(),
            previous,
        };
        self.append(now, event)?;
        self.remove(&self.home.activity_file(&self.project, self.code.number))?;
        self.save(&claim)?;
        Ok(claim)
    }

    /// A stop between the `release` entry and the removal of the files leaves a held claim.
    fn record_again(&self, now: SystemTime, session: &str, history: &History) -> Result<()> {
        match last_claim_entry(history) {
            Some((ClaimAction::Release, _)) => {
                let event = Event::Claim {
                    action: ClaimAction::Acquire,
                    session: session.to_owned(),
                    previous: None,
                };
                self.append(now, event)
            }
            _ => Ok(()),
        }
    }

    /// Moves the runs that `ended` picks into the history as `abandoned`.
    pub(super) fn abandon(
        &self,
        claim: &mut Claim,
        history: &History,
        now: SystemTime,
        ended: impl Fn(&RunningAgent) -> bool,
    ) -> Result<()> {
        let (gone, running) = std::mem::take(&mut claim.running_agents)
            .into_iter()
            .partition(|agent| ended(agent));
        claim.running_agents = running;
        let gone: Vec<RunningAgent> = gone;
        for agent in gone {
            // Already there when a stop came between the history and the claim file.
            if history.run_record(agent.run.run).is_none() {
                let record = RunRecord {
                    run: agent.run,
                    session: claim.session.clone(),
                    ended_at: None,
                    duration_ms: None,
                    tokens: None,
                    outcome: Outcome::Abandoned,
                    invocation_failed: false,
                };
                self.append(now, Event::Run(Box::new(record)))?;
            }
        }
        Ok(())
    }

    fn remove(&self, path: &Path) -> Result<()> {
        match fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at(path)(error)),
            _ => Ok(()),
        }
    }

    /// Changes the claim of `session`; `false`, and nothing written, when it has none or `may`
    /// refuses.
    fn change(
        &self,
        session: &str,
        may: impl Fn(&Claim) -> bool,
        change: impl FnOnce(&mut Claim),
    ) -> Result<bool> {
        match self.load()?.0 {
            Some(mut claim) if claim.session == session && may(&claim) => {
                change(&mut claim);
                self.save(&claim).map(|()| true)
            }
            _ => Ok(false),
        }
    }

    /// What an action of a factory step checks before it writes (FR-ARC-016): it is refused when
    /// another session holds the claim or took it over. Its own claim is renewed; without a claim
    /// that is held the action runs and takes none.
    pub fn check(&self, now: SystemTime, session: &SessionId) -> Result<()> {
        let session = session.0.as_str();
        match self.load()?.0 {
            Some(claim) if claim.is_held(now) && claim.session != session => {
                Err(self.refusal(&self.history()?, session, &claim))
            }
            Some(claim) if claim.is_held(now) => self.renew(now, session).map(drop),
            _ => match taken_over(&self.history()?, session) {
                Some(time) => Err(Error::TaskTakenOver {
                    task: self.code.clone(),
                    time,
                }),
                None => Ok(()),
            },
        }
    }

    /// Records activity of the held claim and clears the waiting mark. A lapsed or taken over
    /// claim stays as it is.
    pub fn renew(&self, now: SystemTime, session: &str) -> Result<bool> {
        self.change(
            session,
            |claim| claim.is_held(now),
            |claim| {
                claim.last_activity_at = now.into();
                claim.stop_waiting();
            },
        )
    }

    /// One check of the waiting action: activity, and the mark that the session waits.
    pub fn wait(&self, now: SystemTime, session: &str, until: SystemTime) -> Result<bool> {
        self.change(
            session,
            |claim| claim.is_held(now),
            |claim| {
                claim.last_activity_at = now.into();
                claim.waiting = true;
                claim.wait_until = Some(until.into());
            },
        )
    }

    /// The factory step checked for `hook-error` from the event log that it read at
    /// `read_started`. Not activity.
    pub fn set_hook_checked(&self, read_started: SystemTime, session: &str) -> Result<bool> {
        self.change(
            session,
            |_| true,
            |claim| {
                claim.hook_checked_at = Some(read_started.into());
            },
        )
    }

    /// Ends the claim of `session`: abandons its runs, records `release`, and removes both files.
    /// Releasing again writes nothing.
    pub fn release(&self, now: SystemTime, session: &str) -> Result<()> {
        let (claim, _) = self.load()?;
        let history = self.history()?;
        let previous = match claim {
            Some(claim) if claim.session != session => {
                return Err(self.refusal(&history, session, &claim));
            }
            Some(mut claim) => {
                self.abandon(&mut claim, &history, now, |_| true)?;
                (!claim.is_held(now)).then(|| PreviousClaim {
                    previous_last_activity_at: claim.last_activity(),
                    previous_session: claim.session,
                })
            }
            None => {
                let had_it = history.entries.iter().any(|entry| {
                    matches!(&entry.event, Event::Claim { session: actor, .. } if actor == session)
                });
                if !had_it {
                    return Ok(());
                }
                if let Some(time) = taken_over(&history, session) {
                    let task = self.code.clone();
                    return Err(Error::TaskTakenOver { task, time });
                }
                // Only the session that has the claim now may end it.
                let holds = |(action, holder)| action != ClaimAction::Release && holder == session;
                if !last_claim_entry(&history).is_some_and(holds) {
                    return Ok(());
                }
                // The claim of the holder cannot be read, so its run numbers may be known to
                // the event log only.
                let notice = Event::Notice {
                    key: key::TASK_DATA_INVALID.name().to_owned(),
                    criteria: None,
                };
                self.append(now, notice)?;
                None
            }
        };
        let event = Event::Claim {
            action: ClaimAction::Release,
            session: session.to_owned(),
            previous,
        };
        self.append(now, event)?;
        self.remove(&self.home.activity_file(&self.project, self.code.number))?;
        self.remove(&self.home.claim_file(&self.project, self.code.number))
    }
}
