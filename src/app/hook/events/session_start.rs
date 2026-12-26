//! `session-start`: hands the session of the CLI agent to later commands. It records nothing.

use crate::hook::{Context, export_session};

pub fn handle(context: &Context, raw: &str) -> Option<String> {
    let (input, session) = context.input(raw, |input| input.session().map(str::to_owned))?;
    drop(input);
    export_session(context, &session);
    None
}
