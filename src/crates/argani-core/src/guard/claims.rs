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
        names.extend(entry?.file_name().into_string().ok());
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
    let mut claims = Vec::new();
    for project in names(&home.root().join("projects"))? {
        let folder = home.project_folder(&project);
        if !folder.is_dir() {
            continue;
        }
        for name in names(&folder.join("claims"))? {
            let Some(number) = name
                .strip_suffix(".json")
                .and_then(|number| number.parse().ok())
            else {
                continue;
            };
            if let ClaimFile::Present(claim) = read_claim(home, &project, number)?
                && claim.agent_session.as_deref() == Some(session)
            {
                claims.push(SessionClaim {
                    project: project.clone(),
                    number,
                    claim: *claim,
                });
            }
        }
    }
    Ok(claims)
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
