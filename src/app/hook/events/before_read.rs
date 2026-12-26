//! `before-read`: only ever the permission to read a task artifact.

use std::path::Path;

use argani_core::guard::{Decision, judge_read};

use crate::hook::{Context, contained, reply_to_read};

pub fn handle(context: &Context, raw: &str) -> Option<String> {
    let (input, (path, cwd)) = context.input(raw, |input| {
        Some((input.path()?.to_owned(), input.cwd()?.to_owned()))
    })?;
    let home = context.home.as_ref()?;
    let decision = contained(
        || {
            context.guard_stopped(input.session(), false);
            Decision::None
        },
        || judge_read(home, Path::new(&cwd), &path),
    );
    reply_to_read(&decision)
}
