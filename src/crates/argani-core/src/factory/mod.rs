//! Task claims, agent runs, and time limits (FR-BRD-013 to FR-BRD-015).

mod claim;
mod runs;
#[cfg(test)]
mod testing;
mod time_limit;

pub use claim::{
    CLAIM_HELD_FOR, CLAIM_SCHEMA_VERSION, Claim, ClaimFile, RunningAgent, SessionId, StartRequest,
    Started, TaskClaim, new_session,
};
pub use runs::{Report, ReturnedRun};
pub use time_limit::{is_exceeded, limit_minutes, record_exceeded, time_used};
