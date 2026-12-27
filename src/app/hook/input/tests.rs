use std::path::Path;

use argani_core::guard::{Caller, Change};
use serde_json::{Value, json};

use super::{Input, read_transcript};

fn fixture(name: &str) -> String {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/server/fixtures");
    std::fs::read_to_string(fixtures.join(name)).unwrap()
}

/// What the core is handed of `input` for the event `name`.
fn neutral(name: &str, input: &Input) -> Value {
    let actor = input.actor();
    let (caller, agent) = match actor.caller {
        Caller::Main => ("main", None),
        Caller::Subagent(agent) => ("subagent", Some(agent)),
        Caller::Unknown => ("unknown", None),
    };
    let mut event = json!({"event": name, "session": actor.session, "caller": caller,
        "callerAgent": agent, "callerInstance": input.instance(), "cwd": input.cwd()});
    let fields = match name {
        "before-write" => {
            let (tool, change) = input.change();
            let (content, old, new, all) = match change {
                Change::Write(content) => (content, None, None, None),
                Change::Edit { old, new, all } => (None, old, new, Some(all)),
            };
            json!({"path": input.path(), "tool": tool, "content": content, "oldText": old,
                "newText": new, "replaceAll": all})
        }
        "before-shell" => json!({"command": input.command()}),
        "before-read" => json!({"path": input.path()}),
        "agent-start" => json!({"agent": input.agent(), "agentInstance": input.instance()}),
        "agent-stop" => {
            let transcript = fixture("hook-input/valid-transcript.jsonl");
            let folder = tempfile::tempdir().unwrap();
            let path = folder.path().join("transcript.jsonl");
            std::fs::write(&path, transcript).unwrap();
            assert_eq!(input.transcript(), Some("/work/web/transcript.jsonl"));
            let end = read_transcript(&path).unwrap();
            json!({"agent": input.agent(), "agentInstance": input.instance(), "input": end.input,
                "tokens": end.tokens, "status": end.status})
        }
        _ => json!({}),
    };
    for (key, value) in fields.as_object().unwrap() {
        event[key] = value.clone();
    }
    event
}

/// One input of Claude Code for each event that PRD-07 section 10.4.2 maps, and for the three
/// write tools.
// req: FR-HOK-001 AC 1
#[test]
fn reads_each_input_of_claude_code_into_its_neutral_event() {
    let expected: Value = serde_json::from_str(&fixture("hook-event/valid-events.json")).unwrap();
    for (name, event) in expected.as_object().unwrap() {
        // The input holds neither; the tests on what the hooks record compare them.
        let mut event = event.clone();
        for field in ["time", "model"] {
            event.as_object_mut().unwrap().remove(field);
        }
        let input = Input::parse(&fixture(&format!("hook-input/{name}.json"))).unwrap();

        let read = neutral(event["event"].as_str().unwrap(), &input);

        assert_eq!(read, event, "{name}");
    }
}
