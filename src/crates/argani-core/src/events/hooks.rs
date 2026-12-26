//! What the hooks record (FR-HOK-009 to FR-HOK-013): their events and the activity of claims.
//! No error of these functions may change a decision of the guard.

use std::io;
use std::path::Path;
use std::time::SystemTime;

use serde_json::{Map, Value, json};

use super::{Envelope, Source};
use crate::guard::{Denial, SessionClaim, TaskPath, project_info, readable_session_claims};
use crate::home::{ArganiHome, CATALOG_SCOPES, HomeState, Timestamp, Tokens};

const MOST_PATH_CHARACTERS: usize = 1024;
const MOST_ERROR_CHARACTERS: usize = 500;
const OWN_AGENT: &str = "argani:";

/// The task of an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EventTask {
    pub project: String,
    pub number: u64,
}

impl From<&TaskPath> for EventTask {
    fn from(task: &TaskPath) -> Self {
        Self {
            project: task.project.clone(),
            number: task.number,
        }
    }
}

/// The subagent that started or stopped.
#[derive(Clone, Copy, Debug)]
pub struct AgentEvent<'a> {
    pub session: Option<&'a str>,
    pub agent: &'a str,
    pub instance: Option<&'a str>,
}

/// What is known when an agent stops.
#[derive(Clone, Debug)]
pub struct AgentEnd {
    /// The first message the agent got.
    pub input: Option<String>,
    pub tokens: Option<Tokens>,
    /// `completed`, `failed`, or `unknown`.
    pub status: &'static str,
}

fn write(
    home: &ArganiHome,
    now: SystemTime,
    name: &str,
    session: Option<&str>,
    task: Option<&EventTask>,
    fields: Value,
) -> io::Result<()> {
    let code = task.and_then(|task| {
        let prefix = project_info(home, &task.project).prefix?;
        Some(format!("{prefix}-{}", task.number))
    });
    let envelope = Envelope {
        event: name,
        source: Source::Hook,
        session,
        project: task.map(|task| task.project.as_str()),
        task: code.as_deref(),
    };
    let fields = fields.as_object().cloned().unwrap_or_default();
    home.write_event(now, &envelope, fields).map(drop)
}

/// Cuts `text` and says so in `fields`.
fn limited(fields: &mut Map<String, Value>, key: &str, text: &str, characters: usize) {
    let end = text.char_indices().nth(characters);
    if end.is_some() {
        fields.insert("truncated".to_owned(), json!(true));
    }
    let kept = &text[..end.map_or(text.len(), |(end, _)| end)];
    fields.insert(key.to_owned(), json!(kept));
}

/// The `write-denied` event of a refusal; nothing for one that is not recorded.
pub fn record_denial(
    home: &ArganiHome,
    now: SystemTime,
    session: Option<&str>,
    task: Option<&EventTask>,
    denial: &Denial,
    tool: &str,
    caller: (Option<&str>, Option<&str>),
) -> io::Result<()> {
    if !denial.logged {
        return Ok(());
    }
    let mut fields = Map::from_iter([
        ("tool".to_owned(), json!(tool)),
        ("rule".to_owned(), json!(denial.rule.name())),
        ("callerAgent".to_owned(), json!(caller.0)),
        ("callerInstance".to_owned(), json!(caller.1)),
    ]);
    limited(&mut fields, "path", &denial.path, MOST_PATH_CHARACTERS);
    write(home, now, "write-denied", session, task, fields.into())
}

/// Which work of a hook failed. Only a failure of the guard says that a decision may be missing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Judging a write, a read, or a command.
    Guard,
    /// Recording, which includes the activity of claims.
    Recorder,
}

impl Part {
    fn name(self) -> &'static str {
        match self {
            Self::Guard => "guard",
            Self::Recorder => "recorder",
        }
    }
}

/// The `hook-error` event. `error` never holds anything of the input.
pub fn record_hook_error(
    home: &ArganiHome,
    now: SystemTime,
    session: Option<&str>,
    task: Option<&EventTask>,
    hook_event: &str,
    part: Part,
    error: &str,
) -> io::Result<()> {
    let mut fields = Map::from_iter([
        ("hookEvent".to_owned(), json!(hook_event)),
        ("part".to_owned(), json!(part.name())),
    ]);
    limited(&mut fields, "error", error, MOST_ERROR_CHARACTERS);
    write(home, now, "hook-error", session, task, fields.into())
}

fn current(home: &ArganiHome) -> bool {
    matches!(home.check(), Ok(HomeState::Current))
}

/// Keeps the claims of `session` alive while their agents run (FR-HOK-013). A claim that cannot
/// be read is no failure to record: what is wrong with it is returned.
pub fn record_session_activity(
    home: &ArganiHome,
    now: SystemTime,
    session: &str,
) -> io::Result<Option<io::Error>> {
    if !current(home) {
        return Ok(None);
    }
    let (claims, readable) = readable_session_claims(home, session);
    let mut outcome = Ok(readable.err());
    for found in claims {
        let written = home.record_activity(&found.project, found.number, Some(session), now);
        if written.is_err() {
            outcome = Err(io::Error::other(
                "the activity of a claim cannot be written",
            ));
        }
    }
    outcome
}

/// Adds the line that hands the session to later commands to the environment file of the CLI
/// agent (FR-AGT-010). `session` must be safe in a shell assignment.
pub fn export_session(env_file: &Path, session: &str) -> io::Result<()> {
    let line = format!("export ARGANI_AGENT_SESSION={session}");
    argani_platform::file::append_line(env_file, &line, false)
}

/// The claims of the session, `None` when the agent is not one that is recorded, and what
/// could not be read on the way.
fn recorded(
    home: &ArganiHome,
    event: &AgentEvent<'_>,
) -> (Option<Vec<SessionClaim>>, io::Result<()>) {
    if !current(home) {
        return (None, Ok(()));
    }
    let (claims, outcome) = event.session.map_or_else(
        || (Vec::new(), Ok(())),
        |session| readable_session_claims(home, session),
    );
    let bound = claims
        .iter()
        .flat_map(|found| &found.claim.running_agents)
        .any(|running| running.run.step.agent == event.agent);
    let kept = (bound || event.agent.starts_with(OWN_AGENT)).then_some(claims);
    (kept, outcome)
}

/// What the running runs say about an agent event.
#[derive(Default)]
struct Binding {
    task: Option<EventTask>,
    scope: Option<String>,
    criteria: Option<Vec<String>>,
    round: Option<u32>,
    run: Option<u32>,
}

/// The one running run of the agent among the claims of the session (section 10.8 step 3).
fn only_candidate(claims: &[SessionClaim], agent: &str) -> Binding {
    let mut candidates = claims.iter().flat_map(|found| {
        let runs = found.claim.running_agents.iter();
        runs.filter(|running| running.run.step.agent == agent)
            .map(move |running| (found, &running.run))
    });
    match (candidates.next(), candidates.next()) {
        (Some((found, run)), None) => Binding {
            task: Some(EventTask {
                project: found.project.clone(),
                number: found.number,
            }),
            scope: run.step.scope.clone(),
            criteria: run.step.criteria.clone(),
            round: run.step.round,
            run: Some(run.run),
        },
        _ => Binding::default(),
    }
}

/// The value of a `Key: value` line of an agent input.
fn input_value<'a>(input: &'a str, key: &str) -> Option<&'a str> {
    input
        .lines()
        .find_map(|line| line.strip_prefix(key)?.strip_prefix(':'))
        .map(str::trim)
}

/// The task whose folder the input of an agent names. The folder must be there, so that no
/// other text of the input reaches the event log as a project.
pub fn input_task(home: &ArganiHome, input: &str) -> Option<EventTask> {
    let folder = Path::new(input_value(input, "Task folder")?);
    // Any file below the folder tells which task it is.
    let file = folder.join("request.md").display().to_string();
    match crate::guard::locate(home, home.root(), &file) {
        crate::guard::Target::Home {
            task: Some(task), ..
        } if task.folder.is_dir() => Some(EventTask::from(&task)),
        _ => None,
    }
}

/// The criteria of a list that holds nothing but `AC-n`, each written from its number.
fn criteria_of(value: &str) -> Option<Vec<String>> {
    let criteria: Vec<String> = value
        .split([',', ' '])
        .filter(|item| !item.is_empty())
        .map(|item| {
            let number: u32 = item.strip_prefix("AC-")?.parse().ok()?;
            Some(format!("AC-{number}"))
        })
        .collect::<Option<_>>()?;
    (!criteria.is_empty()).then_some(criteria)
}

/// The binding through the task folder that the input names (section 10.8 step 2).
fn named_task(
    home: &ArganiHome,
    event: &AgentEvent<'_>,
    input: &str,
    outcome: &mut io::Result<()>,
) -> Option<Binding> {
    input_value(input, "Task folder")?;
    // A folder that cannot be used tells no task, and another task must not get its tokens.
    let Some(task) = input_task(home, input) else {
        return Some(Binding::default());
    };
    let checklist = input_value(input, "Checklist");
    let scope = checklist
        .and_then(|value| value.split_whitespace().next())
        .map(str::to_owned);
    let listed = input_value(input, "Acceptance criteria");
    let criteria = listed.and_then(criteria_of);
    let numbered = input_value(input, "Round");
    let round = numbered.and_then(|value| value.parse().ok());
    // A key is used whatever its value, so one that cannot be read matches no run.
    let unreadable = (checklist.is_some() && scope.is_none())
        || (listed.is_some() && criteria.is_none())
        || (numbered.is_some() && round.is_none());
    let claim = match home.read_claim(&task.project, task.number) {
        Ok(crate::factory::ClaimFile::Present(claim)) => Some(claim),
        Ok(_) => None,
        Err(_) => {
            *outcome = Err(io::Error::other("the claim file cannot be read"));
            None
        }
    };
    let sorted = |list: &[String]| {
        let mut list = list.to_vec();
        list.sort();
        list
    };
    let mut matching = claim
        .iter()
        .filter(|claim| !unreadable && claim.agent_session.as_deref() == event.session)
        .flat_map(|claim| &claim.running_agents)
        .map(|running| &running.run)
        .filter(|run| {
            run.step.agent == event.agent
                && round.is_none_or(|round| run.step.round == Some(round))
                && scope.is_none() | (run.step.scope == scope)
                && criteria.as_deref().is_none_or(|wanted| {
                    run.step.criteria.as_deref().map(sorted) == Some(sorted(wanted))
                })
        });
    let run = match (matching.next(), matching.next()) {
        (Some(run), None) => Some(run.run),
        _ => None,
    };
    // Only a scope of the catalog or of the project is recorded.
    let scope = scope.filter(|scope| {
        CATALOG_SCOPES.contains(&scope.as_str())
            || project_info(home, &task.project).scopes.contains(scope)
    });
    Some(Binding {
        task: Some(task),
        scope,
        criteria,
        round,
        run,
    })
}

pub fn record_agent_start(
    home: &ArganiHome,
    now: SystemTime,
    event: &AgentEvent<'_>,
) -> io::Result<()> {
    let (claims, outcome) = recorded(home, event);
    let Some(claims) = claims else {
        return outcome;
    };
    let binding = only_candidate(&claims, event.agent);
    let fields = json!({"agent": event.agent, "agentInstance": event.instance,
        "model": null, "run": binding.run});
    write(
        home,
        now,
        "agent-start",
        event.session,
        binding.task.as_ref(),
        fields,
    )?;
    outcome
}

/// `end` is asked only for an agent that is recorded, because it reads the transcript.
pub fn record_agent_stop(
    home: &ArganiHome,
    now: SystemTime,
    event: &AgentEvent<'_>,
    end: impl FnOnce() -> AgentEnd,
) -> io::Result<()> {
    let (claims, mut outcome) = recorded(home, event);
    let Some(claims) = claims else {
        return outcome;
    };
    let end = end();
    let named = match end.input.as_deref() {
        Some(input) => named_task(home, event, input, &mut outcome),
        None => None,
    };
    let binding = named.unwrap_or_else(|| only_candidate(&claims, event.agent));
    let fields = json!({"agent": event.agent, "agentInstance": event.instance,
        "scope": binding.scope, "criteria": binding.criteria, "round": binding.round,
        "run": binding.run, "status": end.status, "endedAt": Timestamp::from(now),
        "tokens": end.tokens});
    write(
        home,
        now,
        "agent-stop",
        event.session,
        binding.task.as_ref(),
        fields,
    )?;
    outcome
}

#[cfg(test)]
mod tests;
