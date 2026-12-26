//! The subcommands and their options (PRD-09 section 10.2). `--help` prints what is declared here.

use std::path::{Path, PathBuf};

use clap::builder::ValueParser;
use clap::{Args, Parser, Subcommand, ValueEnum};

/// Product version and compilation target, printed by `argani --version`.
pub const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " ", env!("ARGANI_TARGET"));

#[derive(Parser)]
#[command(name = "argani", version = VERSION, propagate_version = true)]
pub struct Arguments {
    #[command(subcommand)]
    pub command: Subcommands,
}

#[derive(Subcommand)]
pub enum Subcommands {
    /// Drive a task through the stages of the factory.
    #[command(flatten_help = true, disable_help_subcommand = true)]
    Factory {
        #[command(subcommand)]
        action: Factory,
    },
    /// Act on one task.
    #[command(flatten_help = true, disable_help_subcommand = true)]
    Task {
        #[command(subcommand)]
        action: Task,
    },
    /// Check one artifact of a task.
    Check {
        /// Task code or slug.
        task: String,
        /// Path of the artifact inside the task folder.
        file: String,
        #[command(flatten)]
        directory: Directory,
    },
    /// Register and inspect projects.
    #[command(flatten_help = true, disable_help_subcommand = true)]
    Project {
        #[command(subcommand)]
        action: Project,
    },
    /// Compute the board.
    Board {
        /// Every project, not only the one of the directory.
        #[arg(long)]
        all: bool,
        /// Write the board of every project to board.json.
        #[arg(long)]
        write: bool,
        #[command(flatten)]
        directory: Directory,
        #[arg(long, hide = true, conflicts_with_all = ["all", "write", "dir"])]
        from_skill: bool,
    },
    /// Rate finished tasks and improve from the ratings.
    #[command(flatten_help = true, disable_help_subcommand = true)]
    Rating {
        #[command(subcommand)]
        action: Rating,
    },
    /// Called by the hooks of the CLI agent.
    Hook { event: HookEvent },
    /// Start, find, or stop the virtual office.
    #[command(flatten_help = true, disable_help_subcommand = true)]
    Office {
        /// Port of the office.
        #[arg(long, value_parser = port(), conflicts_with = "from_skill")]
        port: Option<u16>,
        #[arg(long, hide = true)]
        from_skill: bool,
        #[command(subcommand)]
        action: Option<Office>,
    },
    /// Manage the installed copy of the binary.
    #[command(flatten_help = true, disable_help_subcommand = true)]
    Bin {
        #[command(subcommand)]
        action: Bin,
    },
}

fn port() -> ValueParser {
    clap::value_parser!(u16).range(1024..).into()
}

#[derive(Args)]
pub struct Directory {
    /// Directory that decides the project; the working directory when absent.
    #[arg(long)]
    pub dir: Option<PathBuf>,
}

#[derive(Args)]
pub struct TaskArgument {
    /// Task code or slug.
    pub task: String,
    #[command(flatten)]
    pub directory: Directory,
}

#[derive(Args)]
pub struct AgentSession {
    /// Session of the CLI agent.
    #[arg(long, value_parser = agent_session)]
    pub agent_session: Option<String>,
}

#[derive(Args)]
pub struct ProjectDirectory {
    /// Project directory of the CLI agent.
    #[arg(long, value_parser = project_directory)]
    pub project_dir: Option<PathBuf>,
}

#[derive(Args)]
pub struct InputFile {
    /// File in the input folder that holds what standard input would hold.
    #[arg(long)]
    pub input_file: Option<PathBuf>,
}

/// An action of the orchestrator, which names its session.
#[derive(Args)]
pub struct Claimed {
    #[command(flatten)]
    pub task: TaskArgument,
    /// Orchestrator session.
    #[arg(long, value_parser = session)]
    pub session: String,
    #[command(flatten)]
    pub agent: AgentSession,
}

/// An action that may come from a factory step or from elsewhere.
#[derive(Args)]
pub struct Claimable {
    #[command(flatten)]
    pub task: TaskArgument,
    /// Orchestrator session.
    #[arg(long, value_parser = session)]
    pub session: Option<String>,
    #[command(flatten)]
    pub agent: AgentSession,
}

#[derive(Args)]
pub struct Reported {
    #[command(flatten)]
    pub claimed: Claimed,
    #[command(flatten)]
    pub input: InputFile,
}

#[derive(Subcommand)]
pub enum Factory {
    /// Start or continue a task from the text of the skill.
    Start {
        #[command(flatten)]
        project: ProjectDirectory,
        #[command(flatten)]
        agent: AgentSession,
        #[arg(long, hide = true)]
        from_skill: bool,
    },
    /// Return the next step of a task.
    Step(Claimed),
    /// Record the end of an agent run.
    ReportRun(Reported),
    /// Split a task.
    Split(Reported),
    /// Change the time limit of a task.
    TimeLimit(Reported),
    /// Release the claim of a task.
    Release(Claimed),
    /// Record a follow-up link.
    RecordLink(Reported),
}

#[derive(Subcommand)]
pub enum Task {
    /// Wait for the answer of the human.
    Wait(Claimed),
    /// Bring the task records up to date.
    Sync(Claimable),
    /// Run a command of the human from the text of the skill.
    #[command(name = "command")]
    FromText {
        #[command(flatten)]
        agent: AgentSession,
        /// Target of `revise`.
        #[arg(long, hide = true, requires = "from_skill")]
        revise_target: Option<ReviseTarget>,
        #[arg(long, hide = true)]
        from_skill: bool,
    },
    /// Approve the intent or the spec.
    Approve {
        #[command(flatten)]
        task: TaskArgument,
        gate: ReviseTarget,
        /// Orchestrator session.
        #[arg(long, value_parser = session)]
        session: Option<String>,
        #[command(flatten)]
        agent: AgentSession,
    },
    /// Copy the project files before a build.
    CreateSnapshot(Claimed),
    /// Open a review round.
    OpenRound(Claimed),
    /// Run the acceptance criteria that are commands.
    RunAcceptance(Claimed),
    /// Record the results of acceptance criteria.
    RecordAcceptance {
        #[command(flatten)]
        task: TaskArgument,
        #[command(flatten)]
        input: InputFile,
        #[command(flatten)]
        agent: AgentSession,
    },
    /// Add the evidence that a human gave.
    AddHumanEvidence(Claimed),
    /// Run a handover step that is a command.
    RunHandoverStep(Claimed),
    /// Record the result of a handover step that is a skill.
    ReportHandoverStep(Reported),
    /// Record that the task needs the human.
    NeedsHuman {
        #[command(flatten)]
        task: TaskArgument,
        /// Name of the reason.
        reason: String,
        /// Orchestrator session.
        #[arg(long, value_parser = session)]
        session: String,
        #[command(flatten)]
        input: InputFile,
        #[command(flatten)]
        agent: AgentSession,
    },
}

#[derive(Subcommand)]
pub enum Project {
    /// Propose the configuration of a project.
    Propose {
        #[command(flatten)]
        directory: Directory,
        #[command(flatten)]
        project: ProjectDirectory,
        #[arg(long, hide = true, conflicts_with = "dir")]
        from_skill: bool,
    },
    /// List the subagents and skills of a project.
    Components {
        #[command(flatten)]
        project: ProjectDirectory,
    },
    /// Register or update a project.
    Register {
        #[command(flatten)]
        directory: Directory,
        #[command(flatten)]
        input: InputFile,
    },
}

#[derive(Subcommand)]
pub enum Rating {
    /// Classify the reasons of a rating.
    Classify {
        #[command(flatten)]
        task: TaskArgument,
        #[command(flatten)]
        input: InputFile,
    },
    /// Propose an improvement.
    Propose {
        #[command(flatten)]
        task: TaskArgument,
        #[command(flatten)]
        input: InputFile,
    },
    /// Decide on a proposed improvement.
    Decide {
        /// Number of the proposal, IMP#n.
        proposal: String,
        #[command(flatten)]
        input: InputFile,
    },
}

#[derive(Subcommand)]
pub enum Office {
    /// Stop the office.
    Stop,
    #[command(hide = true)]
    Serve {
        #[arg(long, value_parser = port())]
        port: u16,
    },
}

#[derive(Subcommand)]
pub enum Bin {
    /// Remove the installed copy, the PATH link, and the PATH block.
    Uninstall,
    /// Record the answer about the PATH block.
    PathConsent { answer: Consent },
}

#[derive(Clone, Copy, ValueEnum)]
pub enum ReviseTarget {
    Intent,
    Spec,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum Consent {
    Yes,
    No,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum HookEvent {
    BeforeWrite,
    BeforeShell,
    BeforeRead,
    AgentStart,
    AgentStop,
    AfterTool,
    SessionStart,
}

/// 32 lowercase hexadecimal digits (FR-ARC-016).
fn session(value: &str) -> Result<String, &'static str> {
    let hexadecimal = |byte: u8| matches!(byte, b'0'..=b'9' | b'a'..=b'f');
    (value.len() == 32 && value.bytes().all(hexadecimal))
        .then(|| value.to_owned())
        .ok_or("not a session")
}

/// `[A-Za-z0-9._-]+`.
pub fn is_agent_session(value: &str) -> bool {
    !value.is_empty()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._-".contains(&byte))
}

fn agent_session(value: &str) -> Result<String, &'static str> {
    is_agent_session(value)
        .then(|| value.to_owned())
        .ok_or("not a session of the CLI agent")
}

/// An absolute path of a folder that is safe inside double quotes.
fn project_directory(value: &str) -> Result<PathBuf, &'static str> {
    let path = Path::new(value);
    (path.is_absolute() && path.is_dir() && !value.contains(['"', '$', '`']))
        .then(|| path.to_owned())
        .ok_or("not a project directory")
}
