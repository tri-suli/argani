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
    let judged = contained(
        || {
            let decision = failed_shell(&installation, &event);
            context.guard_stopped(input.session(), decision.is_some());
            Err(decision)
        },
        || {
            panic_point("hook-after-normalize");
            Ok(refuse_shell(&installation, &event, &bound))
        },
    );
    let decision = match judged {
        Ok(Some(refused)) | Err(Some(refused)) => refused,
        // A failure, here or before, never gives the permission.
        Ok(None) => {
            let stopped = || {
                context.guard_stopped(input.session(), false);
                false
            };
            if contained(stopped, || allows_shell(&installation, &event)) {
                Decision::Allow
            } else {
                Decision::None
            }
        }
        Err(None) => Decision::None,
    };
    let line = reply(context, &input, "shell", decision);
    context.record_activity(input.session());
    line
}
