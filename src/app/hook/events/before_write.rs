//! `before-write`: the guard decides, then the call counts as activity of the claim.

use std::path::Path;

use argani_core::guard::{Decision, failed_write, judge_write, locate};
use argani_platform::panic_point;

use crate::hook::{Context, contained, reply};

pub fn handle(context: &Context, raw: &str) -> Option<String> {
    let (input, (path, cwd)) = context.input(raw, |input| {
        Some((input.path()?.to_owned(), input.cwd()?.to_owned()))
    })?;
    panic_point("hook-before-normalize");
    let home = context.home.as_ref()?;
    let target = locate(home, Path::new(&cwd), &path);
    let (tool, change) = input.change();
    let decision = contained(
        || {
            let decision = failed_write(home, &target);
            context.guard_stopped(input.session(), matches!(decision, Decision::Deny(_)));
            decision
        },
        || {
            panic_point("hook-after-normalize");
            judge_write(home, &target, &input.actor(), change)
        },
    );
    let line = reply(context, &input, tool, decision);
    context.record_activity(input.session());
    line
}
