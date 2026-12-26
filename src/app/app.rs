//! Bootstrap of the binary: the only place where subcommands, hook events, and the office router are registered.

use std::ffi::OsString;
use std::process::ExitCode;

use clap::error::ErrorKind;
use clap::{Parser, Subcommand, ValueEnum};

use crate::hook::{self, events};

/// Product version and compilation target, printed by `argani --version`.
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " ", env!("ARGANI_TARGET"));

const EXIT_USAGE: u8 = 2;
/// A failed hook call must not exit with 2, which would refuse the tool (FR-ARC-012).
const EXIT_HOOK_USAGE: u8 = 1;

#[derive(Parser)]
#[command(name = "argani", version = VERSION, arg_required_else_help = true)]
#[command(propagate_version = true)]
struct Arguments {
    #[command(subcommand)]
    command: Action,
}

#[derive(Subcommand)]
enum Action {
    /// Called by the hooks of the CLI agent.
    Hook { event: HookEvent },
}

#[derive(Clone, Copy, ValueEnum)]
enum HookEvent {
    BeforeWrite,
    BeforeShell,
    BeforeRead,
    AgentStart,
    AgentStop,
    AfterTool,
    SessionStart,
}

fn run_hook(event: HookEvent) -> ExitCode {
    match event {
        HookEvent::BeforeWrite => hook::run("before-write", events::before_write::handle),
        HookEvent::BeforeShell => hook::run("before-shell", events::before_shell::handle),
        HookEvent::BeforeRead => hook::run("before-read", events::before_read::handle),
        HookEvent::AgentStart => hook::run("agent-start", events::agent_start::handle),
        HookEvent::AgentStop => hook::run("agent-stop", events::agent_stop::handle),
        HookEvent::AfterTool => hook::run("after-tool", events::after_tool::handle),
        HookEvent::SessionStart => hook::run("session-start", events::session_start::handle),
    }
}

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> ExitCode {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    let for_hook = arguments.get(1).is_some_and(|word| word == "hook");
    match Arguments::try_parse_from(arguments) {
        Ok(Arguments {
            command: Action::Hook { event },
        }) => run_hook(event),
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) =>
        {
            print!("{error}");
            ExitCode::SUCCESS
        }
        Err(error) if for_hook => {
            let text = error.to_string();
            eprintln!("{}", text.lines().next().unwrap_or_default());
            ExitCode::from(EXIT_HOOK_USAGE)
        }
        Err(error) => {
            eprint!("{error}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_names_the_product_version_and_the_target() {
        let error = Arguments::try_parse_from(["argani", "--version"])
            .err()
            .unwrap();

        assert_eq!(error.kind(), ErrorKind::DisplayVersion);
        assert_eq!(
            error.to_string(),
            format!(
                "argani {} {}\n",
                env!("CARGO_PKG_VERSION"),
                env!("ARGANI_TARGET")
            )
        );
    }
}
