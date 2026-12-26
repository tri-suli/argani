//! `after-tool`: only the activity of the claim.

use crate::hook::Context;

pub fn handle(context: &Context, raw: &str) -> Option<String> {
    let (input, ()) = context.input(raw, |_| Some(()))?;
    context.record_activity(input.session());
    None
}
