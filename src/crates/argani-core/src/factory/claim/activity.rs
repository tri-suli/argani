//! `claims/<number>.activity.json`: a hook keeps the claim of a long agent run alive, without a
//! lock and without touching the claim file (FR-BRD-013).

use std::fs;
use std::time::{Duration, SystemTime};

use argani_platform::file;
use serde::{Deserialize, Serialize};

use super::{CLAIM_SCHEMA_VERSION, Claim, ClaimFile};
use crate::home::error::at;
use crate::home::{ArganiHome, Result, Timestamp};

/// One write a minute is enough to hold a claim.
const WRITE_EVERY: Duration = Duration::from_secs(60);

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Activity {
    #[serde(default)]
    schema_version: u64,
    agent_session: Option<String>,
    at: Timestamp,
}

impl ArganiHome {
    /// When the hooks last saw the CLI agent session of `claim`. A claim without a session has
    /// no activity of its own.
    pub(super) fn activity_of(
        &self,
        claim: &Claim,
        project: &str,
        number: u64,
    ) -> Option<Timestamp> {
        claim.agent_session.as_ref()?;
        let content = fs::read(self.activity_file(project, number)).ok()?;
        let activity: Activity = serde_json::from_slice(&content).ok()?;
        (activity.agent_session == claim.agent_session).then_some(activity.at)
    }

    /// Called for any hook event of a session; `true` when the file was written. It is written
    /// only for a held claim of this session with a running agent, so a lapsed or taken over
    /// claim never comes back.
    pub fn record_activity(
        &self,
        project: &str,
        number: u64,
        agent_session: Option<&str>,
        now: SystemTime,
    ) -> Result<bool> {
        let ClaimFile::Present(claim) = self.read_claim(project, number)? else {
            return Ok(false);
        };
        let fresh = claim.activity_at.is_some_and(|at| {
            now.duration_since(at.time())
                .is_ok_and(|age| age < WRITE_EVERY)
        });
        if agent_session.is_none()
            || claim.agent_session.as_deref() != agent_session
            || claim.running_agents.is_empty()
            || !claim.is_held(now)
            || fresh
        {
            return Ok(false);
        }
        let activity = Activity {
            schema_version: CLAIM_SCHEMA_VERSION,
            agent_session: claim.agent_session,
            at: now.into(),
        };
        let path = self.activity_file(project, number);
        // A file of a newer schema is never overwritten (PRD-05 section 10.2).
        let newer = fs::read(&path)
            .ok()
            .and_then(|content| serde_json::from_slice::<serde_json::Value>(&content).ok())
            .is_some_and(|old| old["schemaVersion"].as_u64() > Some(CLAIM_SCHEMA_VERSION));
        if newer {
            return Ok(false);
        }
        serde_json::to_vec(&activity)
            .map_err(std::io::Error::from)
            .and_then(|content| file::write_atomic(&path, &content, false))
            .map_err(at(&path))
            .map(|()| true)
    }
}
