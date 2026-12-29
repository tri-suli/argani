//! The claims that belong to a CLI agent session, over all projects.

use std::fs;
use std::io;

use super::{Actor, Caller};
use crate::factory::{Claim, ClaimFile};
use crate::home::ArganiHome;

/// A readable claim and the task it is for.
#[derive(Clone, Debug)]
pub struct SessionClaim {
    pub project: String,
    pub number: u64,
    pub claim: Claim,
}

/// The names in a folder that exists; a folder that does not is empty.
fn names(folder: &std::path::Path) -> io::Result<Vec<String>> {
    let entries = match fs::read_dir(folder) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    let mut names = Vec::new();
    for entry in entries {
        names.extend(entry?.file_name().into_string().ok()); // coverage: excluded - a folder that opens is read
    }
    names.sort();
    Ok(names)
}

pub(super) fn read_claim(home: &ArganiHome, project: &str, number: u64) -> io::Result<ClaimFile> {
    home.read_claim(project, number)
        .map_err(|_| io::Error::other("the claim file cannot be read"))
}

/// Every claim whose `agentSession` is `session`. A claim that is damaged or of a newer version
/// does not say whose it is, so it is not one of them.
pub fn session_claims(home: &ArganiHome, session: &str) -> io::Result<Vec<SessionClaim>> {
    let (claims, outcome) = readable_session_claims(home, session);
    outcome.map(|()| claims)
}

/// Like [`session_claims`] for a recorder: a claim that cannot be read is left out, and the
/// error stands beside the others.
pub(crate) fn readable_session_claims(
    home: &ArganiHome,
    session: &str,
) -> (Vec<SessionClaim>, io::Result<()>) {
    let mut claims = Vec::new();
    let mut outcome = Ok(());
    let projects = names(&home.root().join("projects")).unwrap_or_else(|error| {
        outcome = Err(error);
        Vec::new()
    });
    for project in projects {
        let folder = home.project_folder(&project);
        if !folder.is_dir() {
            continue;
        }
        let files = names(&folder.join("claims")).unwrap_or_else(|error| {
            outcome = Err(error);
            Vec::new()
        });
        for name in files {
            let Some(number) = name
                .strip_suffix(".json")
                .and_then(|number| number.parse().ok())
            else {
                continue;
            };
            match read_claim(home, &project, number) {
                Ok(ClaimFile::Present(claim))
                    if claim.agent_session.as_deref() == Some(session) =>
                {
                    claims.push(SessionClaim {
                        project: project.clone(),
                        number,
                        claim: *claim,
                    });
                }
                Ok(_) => {}
                Err(error) => outcome = Err(error),
            }
        }
    }
    (claims, outcome)
}

/// Whether the caller works on a claimed task: an Argani agent always does, another subagent
/// when a claim of its session runs it, and the main session when it holds a claim.
pub fn is_bound(home: &ArganiHome, actor: &Actor<'_>) -> io::Result<bool> {
    let Some(session) = actor.session else {
        return Ok(false);
    };
    let claims = session_claims(home, session)?;
    Ok(match actor.caller {
        Caller::Subagent(name) => claims
            .iter()
            .flat_map(|found| &found.claim.running_agents)
            .any(|running| running.run.step.agent == name),
        Caller::Main | Caller::Unknown => !claims.is_empty(),
    })
}

#[cfg(test)]
mod tests;
