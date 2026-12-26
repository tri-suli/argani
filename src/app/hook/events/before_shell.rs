//! `before-shell`: refusals first, then the permission of a launcher call.

use std::path::Path;

use argani_core::guard::{
    Decision, Installation, ShellEvent, allows_shell, failed_shell, is_bound, refuse_shell,
};
use argani_platform::panic_point;

use crate::hook::{Context, contained, reply};

pub fn handle(context: &Context, raw: &str) -> Option<String> {
    let (input, (command, cwd)) = context.input(raw, |input| {
        Some((input.command()?.to_owned(), input.cwd()?.to_owned()))
    })?;
    panic_point("hook-before-normalize");
    let installation = Installation {
        home: context.home.as_ref(),
        user_home: context.user_home.as_deref(),
        launcher: context.launcher.as_deref(),
    };
    let event = ShellEvent {
        command: &command,
        cwd: Path::new(&cwd),
        actor: input.actor(),
    };
    let bound = || {
        installation
            .home
            .map_or(Ok(false), |home| is_bound(home, &event.actor))
    };
    let refused = contained(
        || failed_shell(&installation, &event),
        || {
            panic_point("hook-after-normalize");
            refuse_shell(&installation, &event, &bound)
        },
    );
    let decision = refused.unwrap_or_else(|| {
        // A failure here never gives the permission.
        if contained(|| false, || allows_shell(&installation, &event)) {
            Decision::Allow
        } else {
            Decision::None
        }
    });
    let line = reply(context, &input, "shell", decision);
    context.record_activity(input.session());
    line
}
