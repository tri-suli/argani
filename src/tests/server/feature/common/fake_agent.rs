//! The fake agent (FR-QAS-003): plays the orchestrator and every agent from a script, and reaches
//! the binary only as a process: subcommands, hooks, files, and machine output.
//!
//! Every subcommand runs as Claude Code would run it: a shell command `sh "<launcher>" ...` between
//! the hooks `before-shell` and `after-tool`, with the input of the subcommand as a heredoc.

use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde::Deserialize;
use serde_json::{Value, json};

use super::process::{TestHome, run};

/// The session id that Claude Code would put into the hook input.
const SESSION: &str = "00000000-0000-4000-8000-000000000001";
/// Heredoc markers: the one the skills use for the text of the user, and one for other input.
const TEXT_MARKER: &str = "ARGANI_TEXT";
const INPUT_MARKER: &str = "ARGANI_INPUT";
/// Must never reach the event log of the binary.
const LAST_ASSISTANT_MESSAGE: &str = "marker-of-the-last-assistant-message";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Script {
    /// The stage at which a `stop` step ends the run successfully.
    pub until: String,
    /// Each step is played at most once, the first that fits first.
    pub steps: Vec<Step>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub stage: String,
    pub agent: String,
    #[serde(default)]
    pub actions: Vec<Action>,
    #[serde(default)]
    pub end: End,
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case", deny_unknown_fields)]
pub enum Action {
    Read {
        #[serde(default)]
        folder: Folder,
        path: PathBuf,
    },
    Write {
        #[serde(default)]
        folder: Folder,
        path: PathBuf,
        content: String,
    },
    /// A subcommand of the binary, as an agent runs it from the shell.
    Argani {
        arguments: Vec<String>,
        #[serde(default)]
        input: String,
    },
}

/// What a relative path of an action starts from.
#[derive(Default, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Folder {
    #[default]
    Task,
    Working,
}

#[derive(Default, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum End {
    /// The agent ends and the orchestrator reports it.
    #[default]
    Report,
    /// The agent could not be started.
    InvocationFailed,
    /// Everything stops in the middle of the run: no end hook and no report.
    Stop,
}

#[derive(Debug, Default)]
pub struct Outcome {
    /// Paths and commands that a hook denied.
    pub denied: Vec<String>,
}

pub struct FakeAgent<'a> {
    pub launcher: &'a Path,
    pub home: &'a TestHome,
    pub search_path: &'a OsStr,
    pub project: &'a Path,
}

/// Where one agent run takes place.
struct AgentRun {
    /// `agent_id` and `agent_type`, as every hook inside the agent carries them.
    identity: Value,
    transcript: PathBuf,
    task_folder: PathBuf,
    working_directory: PathBuf,
}

impl FakeAgent<'_> {
    pub fn play(&self, script: &Script, request: &str) -> Result<Outcome, String> {
        let mut outcome = Outcome::default();
        self.hook(
            "session-start",
            "SessionStart",
            json!({"source": "startup"}),
        )?;
        let project = self.project.display().to_string();
        let start = self.data(
            &[
                "factory",
                "start",
                "--from-skill",
                "--project-dir",
                &project,
                "--agent-session",
                SESSION,
            ],
            Some((TEXT_MARKER, request)),
        )?;
        let task = text(&start, "task")?;
        let session = text(&start, "session")?;
        let of_task = ["--session", session, "--agent-session", SESSION];
        let mut played = vec![false; script.steps.len()];
        loop {
            let step = [&["factory", "step", task][..], &of_task].concat();
            let next = self.data(&step, None)?;
            let stage = text(&next, "stage")?;
            match text(&next, "kind")? {
                "stop" if stage == script.until => {
                    return all_played(script, &played).map(|()| outcome);
                }
                "agents" => {}
                kind => {
                    return Err(format!(
                        "the fake agent cannot go on at stage '{stage}' with a step of kind '{kind}'"
                    ));
                }
            }
            let agents = next["agents"].as_array().ok_or("'agents' is not a list")?;
            if agents.is_empty() {
                return Err(format!("the step at stage '{stage}' names no agent"));
            }
            // shortcut: the agents of one step run one after another; make them concurrent for
            // FR-QAS-003 AC 5.
            for agent in agents {
                let name = text(agent, "agent")?;
                let index = (0..script.steps.len())
                    .find(|&index| {
                        let step = &script.steps[index];
                        !played[index] && step.stage == stage && step.agent == name
                    })
                    .ok_or_else(|| {
                        format!(
                            "the script has no step left for stage '{stage}' and agent '{name}'"
                        )
                    })?;
                played[index] = true;
                let step = &script.steps[index];
                let number = agent["run"].as_u64().ok_or("'run' is not a number")?;
                let failed = step.end == End::InvocationFailed;
                if !failed {
                    let run = self.start_agent(name, number, text(agent, "input")?)?;
                    for action in &step.actions {
                        self.act(&run, action, &mut outcome)?;
                    }
                    if step.end == End::Stop {
                        return all_played(script, &played).map(|()| outcome);
                    }
                    self.stop_agent(run)?;
                }
                let report = [&["factory", "report-run", task][..], &of_task].concat();
                let input = json!({"run": number, "invocationFailed": failed}).to_string();
                self.data(&report, Some((INPUT_MARKER, &input)))?;
            }
        }
    }

    fn start_agent(&self, name: &str, number: u64, input: &str) -> Result<AgentRun, String> {
        let line = |key: &str| {
            input
                .lines()
                .find_map(|line| line.strip_prefix(key)?.strip_prefix(": "))
                .map(PathBuf::from)
                .ok_or_else(|| format!("the input of '{name}' has no '{key}' line"))
        };
        let task_folder = line("Task folder")?;
        let working_directory = line("Working directory")?;
        let instance = format!("agent-{number}");
        let transcript = self.home.home().join(format!("{instance}.jsonl"));
        write_transcript(&transcript, input)?;
        let identity = json!({"agent_id": instance, "agent_type": name});
        self.hook("agent-start", "SubagentStart", identity.clone())?;
        Ok(AgentRun {
            identity,
            transcript,
            task_folder,
            working_directory,
        })
    }

    fn stop_agent(&self, run: AgentRun) -> Result<(), String> {
        let mut fields = run.identity;
        fields["agent_transcript_path"] = json!(run.transcript);
        fields["last_assistant_message"] = json!(LAST_ASSISTANT_MESSAGE);
        self.hook("agent-stop", "SubagentStop", fields)?;
        Ok(())
    }

    fn act(&self, agent: &AgentRun, action: &Action, outcome: &mut Outcome) -> Result<(), String> {
        let resolve = |folder: &Folder, path: &Path| match folder {
            Folder::Task => agent.task_folder.join(path),
            Folder::Working => agent.working_directory.join(path),
        };
        match action {
            Action::Read { folder, path } => {
                let path = resolve(folder, path);
                let input = json!({"file_path": path});
                let subject = path.display().to_string();
                let allowed =
                    self.tool(Some(&agent.identity), "before-read", "Read", input, || {
                        fs::read(&path).map_err(|error| format!("{subject}: {error}"))
                    })?;
                if allowed.is_none() {
                    outcome.denied.push(subject);
                }
            }
            Action::Write {
                folder,
                path,
                content,
            } => {
                let path = resolve(folder, path);
                let input = json!({"file_path": path, "content": content});
                let subject = path.display().to_string();
                let allowed = self.tool(
                    Some(&agent.identity),
                    "before-write",
                    "Write",
                    input,
                    || {
                        let folder = path.parent().ok_or("a file without a folder")?;
                        fs::create_dir_all(folder)
                            .and_then(|()| fs::write(&path, content))
                            .map_err(|error| format!("{subject}: {error}"))
                    },
                )?;
                if allowed.is_none() {
                    outcome.denied.push(subject);
                }
            }
            Action::Argani { arguments, input } => {
                let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
                let input = (!input.is_empty()).then_some((INPUT_MARKER, input.as_str()));
                match self.shell(Some(&agent.identity), &arguments, input)? {
                    None => outcome.denied.push(arguments.join(" ")),
                    // A refusal is an outcome that the next step shows; anything else is a fault.
                    Some(output) if matches!(output.status.code(), Some(0 | 1)) => {}
                    Some(output) => return Err(format!("{arguments:?} failed: {output:?}")),
                }
            }
        }
        Ok(())
    }

    /// One use of a tool between its hooks; `None` when the hook before it denied it.
    fn tool<T>(
        &self,
        agent: Option<&Value>,
        event: &str,
        tool: &str,
        input: Value,
        body: impl FnOnce() -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        let mut fields = agent.cloned().unwrap_or_else(|| json!({}));
        fields["tool_name"] = json!(tool);
        fields["tool_input"] = input;
        if self.hook(event, "PreToolUse", fields.clone())? {
            return Ok(None);
        }
        let result = body()?;
        self.hook("after-tool", "PostToolUse", fields)?;
        Ok(Some(result))
    }

    /// Runs a subcommand through the shell, for the orchestrator (`agent` is `None`) or an agent.
    fn shell(
        &self,
        agent: Option<&Value>,
        arguments: &[&str],
        input: Option<(&str, &str)>,
    ) -> Result<Option<Output>, String> {
        let launcher = self.launcher.display().to_string();
        let mut line = format!("sh {}", quoted(&launcher));
        for argument in arguments {
            line.push(' ');
            line.push_str(&quoted(argument));
        }
        if let Some((marker, body)) = input {
            if body.lines().any(|found| found == marker) {
                return Err(format!("the input holds a line '{marker}'"));
            }
            line = format!("{line} <<'{marker}'\n{body}\n{marker}");
        }
        let fields = json!({"command": line});
        self.tool(agent, "before-shell", "Bash", fields, || {
            let mut command = self.command("/bin/sh");
            command.args(["-c", &line]);
            run(&mut command, b"").map(|(_, output)| output)
        })
    }

    fn command(&self, program: &str) -> Command {
        let mut command = self.home.command(program, self.search_path);
        command.current_dir(self.project);
        command
    }

    /// Calls a hook with input shaped like Claude Code's; `true` when it denied the tool. Accepts
    /// only the output of PRD-07 section 10.4.3.
    fn hook(&self, event: &str, name: &str, mut input: Value) -> Result<bool, String> {
        input["session_id"] = json!(SESSION);
        input["transcript_path"] = json!(self.home.home().join("session.jsonl"));
        input["cwd"] = json!(self.project);
        input["hook_event_name"] = json!(name);
        let mut command = self.command("sh");
        command.arg(self.launcher).args(["hook", event]);
        let (_, output) = run(&mut command, input.to_string().as_bytes())?;
        let fault = || format!("hook {event} answered wrongly: {output:?}");
        if !output.status.success() || !output.stderr.is_empty() {
            return Err(fault());
        }
        if output.stdout.is_empty() {
            return Ok(false);
        }
        let answer: HookAnswer = serde_json::from_slice(&output.stdout).map_err(|_| fault())?;
        let answer = answer.hook_specific_output;
        let deny = answer.permission_decision == Decision::Deny;
        let decides = event.starts_with("before-") && !(deny && event == "before-read");
        if decides
            && answer.hook_event_name == "PreToolUse"
            && !answer.permission_decision_reason.is_empty()
        {
            Ok(deny)
        } else {
            Err(fault())
        }
    }

    /// Runs a subcommand of the orchestrator and returns `data` of its machine output.
    fn data(&self, arguments: &[&str], input: Option<(&str, &str)>) -> Result<Value, String> {
        let output = self
            .shell(None, arguments, input)?
            .ok_or_else(|| format!("a hook denied {arguments:?} to the orchestrator"))?;
        let fault = || format!("{arguments:?} did not succeed: {output:?}");
        let mut envelope: Value = serde_json::from_slice(&output.stdout).map_err(|_| fault())?;
        if output.status.success() && envelope["schemaVersion"] == 1 && envelope["result"] == "ok" {
            Ok(envelope["data"].take())
        } else {
            Err(fault())
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct HookAnswer {
    hook_specific_output: Permission,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Permission {
    hook_event_name: String,
    permission_decision: Decision,
    permission_decision_reason: String,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum Decision {
    Allow,
    Deny,
}

fn all_played(script: &Script, played: &[bool]) -> Result<(), String> {
    match script
        .steps
        .iter()
        .zip(played)
        .find(|(_, played)| !**played)
    {
        None => Ok(()),
        Some((step, _)) => Err(format!(
            "the step for stage '{}' and agent '{}' was never played",
            step.stage, step.agent
        )),
    }
}

/// One word of a shell command.
fn quoted(word: &str) -> String {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte);
    if !word.is_empty() && word.bytes().all(plain) {
        word.to_owned()
    } else if !word.contains(['"', '$', '`', '\\']) {
        format!("\"{word}\"")
    } else {
        format!("'{}'", word.replace('\'', r"'\''"))
    }
}

fn text<'a>(value: &'a Value, key: &str) -> Result<&'a str, String> {
    value[key]
        .as_str()
        .ok_or_else(|| format!("no text '{key}' in {value}"))
}

/// The first user message is the input of the agent. Then one answer in two lines with the same
/// id, as a streamed answer is written: its `usage` counts once.
fn write_transcript(path: &Path, input: &str) -> Result<(), String> {
    let answer = |text: &str| {
        json!({"type": "assistant", "message": {"id": "message-of-the-answer",
            "role": "assistant", "content": [{"type": "text", "text": text}],
            "usage": {"input_tokens": 10, "output_tokens": 20,
                "cache_creation_input_tokens": 30, "cache_read_input_tokens": 40}}})
    };
    let lines = [
        json!({"type": "user", "message": {"role": "user", "content": input}}),
        answer("Working."),
        answer(LAST_ASSISTANT_MESSAGE),
    ];
    fs::write(path, lines.map(|line| format!("{line}\n")).concat())
        .map_err(|error| format!("{}: {error}", path.display()))
}
