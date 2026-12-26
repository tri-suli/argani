//! `agent-start`: recorded for Argani agents and mapped project subagents.

use argani_core::events::{AgentEvent, record_agent_start};

use crate::hook::Context;

pub fn handle(context: &Context, raw: &str) -> Option<String> {
    let (input, agent) = context.input(raw, |input| input.agent().map(str::to_owned))?;
    let event = AgentEvent {
        session: input.session(),
        agent: &agent,
        instance: input.instance(),
    };
    context.record(event.session, |home| {
        record_agent_start(home, context.now, &event)
    });
    context.record_activity(event.session);
    None
}
