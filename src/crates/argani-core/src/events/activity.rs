//! `claims/<number>.activity.json`: a hook keeps the claim of a long agent run alive, without a
//! lock and without touching the claim file (FR-BRD-013).

use std::time::{Duration, SystemTime};

use argani_platform::file;
use serde_json::json;

use crate::factory::{CLAIM_SCHEMA_VERSION, ClaimFile};
use crate::home::error::at;
use crate::home::{ArganiHome, Result, Timestamp};

/// One write a minute is enough to hold a claim.
const WRITE_EVERY: Duration = Duration::from_secs(60);

impl ArganiHome {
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
        if claim.agent_session.as_deref() != agent_session
            || claim.running_agents.is_empty()
            || !claim.is_held(now)
            || fresh
        {
            return Ok(false);
        }
        let content = json!({
            "schemaVersion": CLAIM_SCHEMA_VERSION,
            "agentSession": agent_session,
            "at": Timestamp::from(now),
        });
        let path = self.activity_file(project, number);
        file::write_atomic(&path, content.to_string().as_bytes(), false)
            .map_err(at(&path))
            .map(|()| true)
    }
}
