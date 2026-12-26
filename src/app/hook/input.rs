//! The only reader of what Claude Code hands to a hook (PRD-07 section 10.4.2), including the two
//! files outside the Argani home that a hook touches.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

use argani_core::events::AgentEnd;
use argani_core::guard::{Actor, Caller, Change};
use argani_core::home::Tokens;
use serde::de::{Deserializer, Visitor};
use serde::{Deserialize, Serialize, Serializer};
use serde_json::Value;

use super::Context;

/// One JSON object of the hook input.
pub struct Input(Value);

/// A text that may hold half of a surrogate pair, which no `String` can; it is replaced.
struct Lossy(String);

impl<'de> Deserialize<'de> for Lossy {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Text;
        impl Visitor<'_> for Text {
            type Value = Lossy;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a text")
            }

            fn visit_bytes<E>(self, bytes: &[u8]) -> Result<Lossy, E> {
                Ok(Lossy(String::from_utf8_lossy(bytes).into_owned()))
            }
        }
        deserializer.deserialize_bytes(Text)
    }
}

impl Serialize for Lossy {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.0)
    }
}

/// What a decision still needs of an input with such a text. The new content is left out, so a
/// file that is judged by it counts as unknown.
#[derive(Deserialize, Serialize)]
struct Readable {
    session_id: Option<Lossy>,
    cwd: Option<Lossy>,
    agent_type: Option<Lossy>,
    agent_id: Option<Lossy>,
    agent_transcript_path: Option<Lossy>,
    tool_name: Option<Lossy>,
    tool_input: Option<ReadableTool>,
}

#[derive(Deserialize, Serialize)]
struct ReadableTool {
    file_path: Option<Lossy>,
    notebook_path: Option<Lossy>,
    command: Option<Lossy>,
}

/// The session of an input that is damaged elsewhere (FR-HOK-016 (c)).
pub fn session_of(raw: &str) -> Option<String> {
    let (_, rest) = raw.split_once("\"session_id\"")?;
    let value = rest.trim_start().strip_prefix(':')?.trim_start();
    let (session, _) = value.strip_prefix('"')?.split_once('"')?;
    is_session(session).then(|| session.to_owned())
}

/// `[A-Za-z0-9._-]+`, which is safe in a shell assignment.
fn is_session(session: &str) -> bool {
    !session.is_empty()
        && session
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

impl Input {
    pub fn parse(raw: &str) -> Option<Self> {
        serde_json::from_str(raw)
            .ok()
            .or_else(|| {
                let readable: Readable = serde_json::from_str(raw).ok()?;
                serde_json::to_value(readable).ok()
            })
            .filter(Value::is_object)
            .map(Self)
    }

    fn text(&self, key: &str) -> Option<&str> {
        self.0.get(key).and_then(Value::as_str)
    }

    fn of_tool(&self, key: &str) -> Option<&str> {
        self.0.get("tool_input")?.get(key)?.as_str()
    }

    pub fn session(&self) -> Option<&str> {
        self.text("session_id")
    }

    pub fn cwd(&self) -> Option<&str> {
        self.text("cwd")
    }

    pub fn agent(&self) -> Option<&str> {
        self.text("agent_type")
    }

    pub fn instance(&self) -> Option<&str> {
        self.text("agent_id")
    }

    /// A call with an instance comes from a subagent.
    pub fn actor(&self) -> Actor<'_> {
        Actor {
            session: self.session(),
            caller: match self.instance() {
                Some(_) => Caller::Subagent(self.agent().unwrap_or_default()),
                None => Caller::Main,
            },
        }
    }

    pub fn command(&self) -> Option<&str> {
        self.of_tool("command")
    }

    /// The target of a write, edit, or read tool.
    pub fn path(&self) -> Option<&str> {
        self.of_tool("file_path")
            .or_else(|| self.of_tool("notebook_path"))
    }

    /// The name of the tool in the event log, and what it is about to change.
    pub fn change(&self) -> (&'static str, Change<'_>) {
        match self.text("tool_name") {
            Some("Write") => ("write", Change::Write(self.of_tool("content"))),
            _ => (
                "edit",
                Change::Edit {
                    old: self.of_tool("old_string"),
                    new: self.of_tool("new_string"),
                    all: self
                        .0
                        .pointer("/tool_input/replace_all")
                        .and_then(Value::as_bool)
                        .unwrap_or(false),
                },
            ),
        }
    }

    pub fn transcript(&self) -> Option<&str> {
        self.text("agent_transcript_path")
    }
}

/// The text of a transcript message, which is a string or a list of blocks.
fn message_text(content: &Value) -> Option<String> {
    match content {
        Value::String(text) => Some(text.clone()),
        Value::Array(blocks) => {
            let texts: Vec<&str> = blocks
                .iter()
                .filter_map(|block| block.get("text")?.as_str())
                .collect();
            (!texts.is_empty()).then(|| texts.join("\n"))
        }
        _ => None,
    }
}

/// The four counts of one usage report; `None` when it has none of them.
fn counts(usage: &Value) -> Option<[u64; 4]> {
    let found = [
        "input_tokens",
        "output_tokens",
        "cache_creation_input_tokens",
        "cache_read_input_tokens",
    ]
    .map(|key| usage.get(key).and_then(Value::as_u64));
    found
        .iter()
        .any(Option::is_some)
        .then(|| found.map(Option::unwrap_or_default))
}

/// What is counted of a transcript line, without reading its content.
#[derive(Default, Deserialize)]
struct Reported {
    message: Option<Counted>,
}

#[derive(Deserialize)]
struct Counted {
    id: Option<Value>,
    usage: Option<Value>,
}

/// Whether a line holds the key that a usage report is under. Looking for it costs much less
/// than parsing, and most of a large transcript is tool results without it.
fn may_report_usage(line: &[u8]) -> bool {
    // shortcut: a key written with escapes is not found; no CLI agent writes one that way.
    std::str::from_utf8(line).map_or(true, |text| text.contains("\"usage\""))
}

/// Who wrote a transcript line, without reading the rest of it.
#[derive(Deserialize)]
struct Kind {
    r#type: Option<String>,
}

/// `None` for a line that is no user message, else the text of the message, which may have none.
fn user_input(line: &[u8]) -> Option<Option<String>> {
    let kind: Kind = serde_json::from_slice(line).ok()?;
    (kind.r#type? == "user").then(|| {
        let entry: Value = serde_json::from_slice(line).ok()?;
        entry.get("message")?.get("content").and_then(message_text)
    })
}

/// The first message of the agent and its token usage, from the whole transcript. A message that
/// is reported more than once counts once, with its last report.
pub fn read_transcript(path: &Path) -> io::Result<AgentEnd> {
    let mut reader = BufReader::new(File::open(path)?);
    let mut line = Vec::new();
    let mut first_user_message = None;
    let mut messages: BTreeMap<String, [u64; 4]> = BTreeMap::new();
    let mut number: u64 = 0;
    while reader.read_until(b'\n', &mut line)? > 0 {
        number += 1;
        first_user_message = first_user_message.or_else(|| user_input(&line));
        let entry: Reported = if may_report_usage(&line) {
            serde_json::from_slice(&line).unwrap_or_default()
        } else {
            Reported::default()
        };
        line.clear();
        let Some(message) = entry.message else {
            continue;
        };
        if let Some(found) = message.usage.as_ref().and_then(counts) {
            let identity = message.id.as_ref().and_then(Value::as_str);
            let identity = identity.map_or_else(|| format!("line {number}"), str::to_owned);
            messages.insert(identity, found);
        }
    }
    let tokens = (!messages.is_empty()).then(|| {
        let [input, output, cache_creation, cache_read] = [0, 1, 2, 3].map(|index| {
            messages
                .values()
                .fold(0_u64, |sum, counts| sum.saturating_add(counts[index]))
        });
        Tokens {
            input,
            output,
            cache_creation,
            cache_read,
            total: input
                .saturating_add(output)
                .saturating_add(cache_creation)
                .saturating_add(cache_read),
        }
    });
    Ok(AgentEnd {
        input: first_user_message.flatten(),
        tokens,
        status: "unknown",
    })
}

/// Adds the line that hands the session to later commands to `$CLAUDE_ENV_FILE` (FR-AGT-010).
pub fn export_session(context: &Context, session: &str) {
    if !is_session(session) {
        return context.failed(None, None, "the session id has unexpected characters");
    }
    let Some(env_file) = std::env::var_os("CLAUDE_ENV_FILE") else {
        return;
    };
    if argani_core::events::export_session(Path::new(&env_file), session).is_err() {
        context.failed(None, None, "the environment file cannot be written");
    }
}

#[cfg(test)]
mod tests;
