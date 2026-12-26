//! Bootstrap of the binary: the only place where subcommands, hook events, and the office router are registered.

use std::ffi::OsString;
use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Mutex, PoisonError};

use argani_messages::Language;
use argani_platform::clock;
use clap::Parser;
use clap::error::ErrorKind;

use crate::cli::answer::{Answer, emit};
use crate::cli::arguments::{
    Arguments, Bin, Factory, HookEvent, Office, Project, Rating, Subcommands, Task, TaskArgument,
};
use crate::cli::call::{self, Call};
use crate::cli::forms::{self, Matched};
use crate::cli::{commands, report};
use crate::hook::{self, events};

/// A failed hook call must not exit with 2, which would refuse the tool (FR-ARC-012).
const EXIT_HOOK_USAGE: u8 = 1;

/// Where the last panic happened, as a source line.
static PANICKED_AT: Mutex<String> = Mutex::new(String::new());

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
    let words: Vec<String> = arguments
        .iter()
        .map(|word| word.to_string_lossy().into_owned())
        .collect();
    let for_hook = words.get(1).is_some_and(|word| word == "hook");
    let parsed = Arguments::try_parse_from(arguments);
    match parsed {
        Ok(Arguments {
            command: Subcommands::Hook { event },
        }) => run_hook(event),
        // The help of the internal `office serve` is not shown either (FR-ARC-008).
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) && !words.iter().any(|word| word == "serve") =>
        {
            emit(&error.to_string(), 0)
        }
        Err(error) if for_hook => {
            let text = error.to_string();
            let _ = writeln!(
                std::io::stderr(),
                "{}",
                text.lines().next().unwrap_or_default()
            );
            ExitCode::from(EXIT_HOOK_USAGE)
        }
        parsed => {
            let matched = forms::matched(&words);
            let as_shown = matched.is_shown();
            let directory = matched.directory().map(Path::to_owned);
            let mut answer = contained(&matched.name(), directory.as_deref(), || {
                answer(parsed, matched)
            });
            let exit = answer.print(as_shown);
            // After the output, also of an action that failed (FR-ARC-004 step 8).
            if let Some(aftermath) = answer.aftermath.take() {
                aftermath.run();
            }
            exit
        }
    }
}

/// The answer of `run`, or `internal-error` when it panics (FR-QAS-027).
fn contained(name: &str, directory: Option<&Path>, run: impl FnOnce() -> Answer) -> Answer {
    // The default report holds the text of the panic, which may come from the input.
    panic::set_hook(Box::new(|panic| {
        let location = panic
            .location()
            .map(|at| format!("{}:{}", at.file(), at.line()));
        *PANICKED_AT.lock().unwrap_or_else(PoisonError::into_inner) = location.unwrap_or_default();
    }));
    panic::catch_unwind(AssertUnwindSafe(run)).unwrap_or_else(|_| {
        let home = call::locate_home().ok();
        let language = home
            .as_ref()
            .map_or(Language::En, |home| call::language_of(home, directory));
        let location = PANICKED_AT.lock().unwrap_or_else(PoisonError::into_inner);
        call::internal_error(home.as_ref(), language, name, &location, clock::now())
    })
}

fn answer(parsed: Result<Arguments, clap::Error>, matched: Matched) -> Answer {
    let home = call::locate_home();
    let language = home.as_ref().map_or(Language::En, |home| {
        call::language_of(home, matched.directory())
    });
    let command = match parsed {
        Ok(arguments) => arguments.command,
        Err(error) => {
            return match error.kind() {
                ErrorKind::Io => {
                    report::io_error(language, "argani", &std::io::Error::other(error))
                }
                ErrorKind::Format => call::internal_error(
                    home.as_ref().ok(),
                    language,
                    &matched.name(),
                    concat!(file!(), ":", line!()),
                    clock::now(),
                ),
                _ => report::usage(language, &matched),
            };
        }
    };
    let home = match home {
        Ok(home) => home,
        Err(error) => return report::core(language, &error, None, &matched.name()),
    };
    let mut call = Call::new(home, matched);
    argani_platform::panic_point("core");
    call.check_path()
        .and_then(|()| subcommand(command, &mut call))
        .unwrap_or_else(|refusal| refusal)
}

/// `office` checks the home itself, because stopping it asks for less (FR-BRD-001).
fn check_home(command: &Subcommands, call: &Call) -> Result<(), Answer> {
    match command {
        Subcommands::Bin {
            action: Bin::Uninstall,
        } => call.check_home_folder(),
        Subcommands::Office { .. } => Ok(()),
        _ => call.check_home(),
    }
}

/// Makes the checks of a subcommand and runs it. `Err` is a refusal before the action.
fn subcommand(command: Subcommands, call: &mut Call) -> Result<Answer, Answer> {
    check_home(&command, call)?;
    if matches!(
        command,
        Subcommands::Factory { .. } | Subcommands::Task { .. }
    ) {
        call::warn_about_agent_session();
    }
    Ok(match command {
        Subcommands::Factory { action } => factory(action, call)?,
        Subcommands::Task { action } => task(action, call)?,
        Subcommands::Check {
            task,
            file,
            directory,
        } => {
            // Refused before anything of it is read (FR-ARC-024).
            if [&task, &file]
                .iter()
                .any(|word| is_path(word, call.home.root()))
            {
                return Err(call.usage());
            }
            let found = call.task(&TaskArgument { task, directory })?;
            commands::check::run(call, &found, &file)
        }
        Subcommands::Project { action } => project(action, call)?,
        Subcommands::Board {
            all,
            write,
            directory,
            from_skill,
        } => {
            let text = call.text(from_skill)?;
            let words: Vec<&str> = text.split(' ').filter(|word| !word.is_empty()).collect();
            if !matches!(words[..], [] | ["--all"]) {
                return Err(call.usage());
            }
            let all = all || !words.is_empty();
            commands::board::run(call, all, write, directory.dir.as_deref())
        }
        Subcommands::Rating { action } => rating(action, call)?,
        // `run` never brings a hook here.
        Subcommands::Hook { .. } => return Err(call.usage()),
        Subcommands::Office {
            port,
            from_skill,
            action,
        } => office(port.is_some(), from_skill, action, call)?,
        Subcommands::Bin { action } => match action {
            Bin::Uninstall => commands::bin::uninstall::run(call),
            Bin::PathConsent { .. } => commands::bin::path_consent::run(call),
        },
    })
}

/// Whether an argument of `check` is a path instead of a task or a name inside the task folder.
fn is_path(word: &str, home: &std::path::Path) -> bool {
    word.starts_with(['/', '~'])
        || word.split('/').any(|part| part == "." || part == "..")
        || word.contains(['$', '`'])
        || word.contains(&*home.to_string_lossy())
}

fn factory(action: Factory, call: &mut Call) -> Result<Answer, Answer> {
    Ok(match action {
        Factory::Start { from_skill, .. } => {
            call.required_text(from_skill)?;
            commands::factory::start::run(call)
        }
        Factory::Step(claimed) => {
            call.task(&claimed.task)?;
            commands::factory::step::run(call)
        }
        Factory::ReportRun(reported) => {
            call.input(&reported.input)?;
            call.task(&reported.claimed.task)?;
            commands::factory::report_run::run(call)
        }
        Factory::Split(reported) => {
            let input = call.input(&reported.input)?;
            let found = call.task(&reported.claimed.task)?;
            commands::factory::split::run(call, &found, &reported.claimed.session, &input)
        }
        Factory::TimeLimit(reported) => {
            let input = call.input(&reported.input)?;
            let found = call.task(&reported.claimed.task)?;
            commands::factory::time_limit::run(call, &found, &reported.claimed.session, &input)
        }
        Factory::Release(claimed) => {
            call.task(&claimed.task)?;
            commands::factory::release::run(call)
        }
        Factory::RecordLink(reported) => {
            let input = call.input(&reported.input)?;
            let found = call.task(&reported.claimed.task)?;
            commands::factory::record_link::run(call, &found, &reported.claimed.session, &input)
        }
    })
}

fn task(action: Task, call: &mut Call) -> Result<Answer, Answer> {
    Ok(match action {
        Task::Wait(claimed) => {
            call.task(&claimed.task)?;
            commands::task::wait::run(call)
        }
        Task::Sync(claimable) => {
            let found = call.task(&claimable.task)?;
            commands::task::sync::run(call, &found, claimable.session.as_deref())
        }
        Task::FromText {
            from_skill,
            revise_target,
            ..
        } => {
            let text = call.text(from_skill)?;
            commands::task::command::run(call, &text, revise_target)?
        }
        Task::Approve {
            task,
            gate,
            session,
            ..
        } => {
            let found = call.task(&task)?;
            commands::task::approve::run(call, &found, gate, session.as_deref())
        }
        Task::CreateSnapshot(claimed) => {
            let found = call.task(&claimed.task)?;
            commands::task::create_snapshot::run(call, &found, &claimed.session)
        }
        Task::OpenRound(claimed) => {
            call.task(&claimed.task)?;
            commands::task::open_round::run(call)
        }
        Task::RunAcceptance(claimed) => {
            call.task(&claimed.task)?;
            commands::task::run_acceptance::run(call)
        }
        Task::RecordAcceptance { task, input, .. } => {
            call.input(&input)?;
            call.task(&task)?;
            commands::task::record_acceptance::run(call)
        }
        Task::AddHumanEvidence(claimed) => {
            call.task(&claimed.task)?;
            commands::task::add_human_evidence::run(call)
        }
        Task::RunHandoverStep(claimed) => {
            call.task(&claimed.task)?;
            commands::task::run_handover_step::run(call)
        }
        Task::ReportHandoverStep(reported) => {
            call.input(&reported.input)?;
            call.task(&reported.claimed.task)?;
            commands::task::report_handover_step::run(call)
        }
        Task::NeedsHuman { task, input, .. } => {
            call.input(&input)?;
            call.task(&task)?;
            commands::task::needs_human::run(call)
        }
    })
}

fn project(action: Project, call: &mut Call) -> Result<Answer, Answer> {
    Ok(match action {
        Project::Propose { from_skill, .. } => {
            if call
                .text(from_skill)?
                .split(' ')
                .any(|word| !word.is_empty())
            {
                return Err(call.usage());
            }
            commands::project::propose::run(call)
        }
        Project::Components { .. } => commands::project::components::run(call),
        Project::Register { directory, input } => {
            let input = call.input(&input)?;
            commands::project::register::run(call, &input, directory.dir.as_deref())
        }
    })
}

fn rating(action: Rating, call: &mut Call) -> Result<Answer, Answer> {
    Ok(match action {
        Rating::Classify { task, input } => {
            call.input(&input)?;
            call.task(&task)?;
            commands::rating::classify::run(call)
        }
        Rating::Propose { task, input } => {
            call.input(&input)?;
            call.task(&task)?;
            commands::rating::propose::run(call)
        }
        Rating::Decide { input, .. } => {
            call.input(&input)?;
            commands::rating::decide::run(call)
        }
    })
}

fn office(
    with_port: bool,
    from_skill: bool,
    action: Option<Office>,
    call: &mut Call,
) -> Result<Answer, Answer> {
    // An action takes none of the options of `office` itself.
    if action.is_some() && (with_port || from_skill) {
        return Err(call.usage());
    }
    let stop = match action {
        Some(Office::Serve { .. }) => {
            call.check_home()?;
            return Ok(commands::office::serve::run(call));
        }
        Some(Office::Stop) => true,
        None => {
            let text = call.text(from_skill)?;
            let words: Vec<&str> = text.split(' ').filter(|word| !word.is_empty()).collect();
            match words[..] {
                [] => false,
                ["stop"] => true,
                ["--port", port] if port.parse::<u16>().is_ok_and(|port| port >= 1024) => false,
                _ => return Err(call.usage()),
            }
        }
    };
    Ok(if stop {
        call.name = "office stop".to_owned();
        call.check_home_folder()?;
        commands::office::stop::run(call)
    } else {
        call.check_home()?;
        commands::office::launch::run(call)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::arguments::VERSION;

    #[test]
    fn version_names_the_product_version_and_the_target() {
        let error = Arguments::try_parse_from(["argani", "--version"])
            .err()
            .unwrap();

        assert_eq!(error.kind(), ErrorKind::DisplayVersion);
        assert_eq!(error.to_string(), format!("argani {VERSION}\n"));
    }

    #[test]
    fn takes_a_word_that_names_the_argani_home_as_a_path() {
        let home = std::path::Path::new("/data/argani");

        assert!(is_path("--dir=/data/argani/x", home));
        assert!(!is_path("intent.md", home));
    }
}
