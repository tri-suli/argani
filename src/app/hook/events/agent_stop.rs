//! `agent-stop`: the run number and the tokens of an agent that ended.

use std::path::Path;

use argani_core::events::{AgentEnd, AgentEvent, record_agent_stop};

use crate::hook::{Context, read_transcript};

pub fn handle(context: &Context, raw: &str) -> Option<String> {
    let (input, agent) = context.input(raw, |input| input.agent().map(str::to_owned))?;
    let event = AgentEvent {
        session: input.session(),
        agent: &agent,
        instance: input.instance(),
    };
    let end = || {
        let unknown = AgentEnd {
            input: None,
            tokens: None,
            status: "unknown",
        };
        let Some(path) = input.transcript() else {
            return unknown;
        };
        let found = read_transcript(Path::new(path)).unwrap_or_else(|_| {
            context.failed(event.session, None, "the agent transcript cannot be read");
            unknown
        });
        if let Some(input) = &found.input {
            context.name_task(input);
        }
        found
    };
    context.record(event.session, |home| {
        record_agent_stop(home, context.now, &event, end)
    });
    context.record_activity(event.session);
    None
}
