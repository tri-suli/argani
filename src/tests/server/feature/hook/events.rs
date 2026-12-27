//! The same neutral event, from an input of Claude Code through the hook and written by hand
//! straight into the guard, gets the same decision (FR-HOK-001).

use argani_core::guard::{
    Actor, Caller, Change, Decision, Installation, ShellEvent, allows_shell, is_bound, judge_read,
    judge_write, locate, refuse_shell,
};
use argani_core::home::ArganiHome;

use super::*;

const EXPECTED: &str = include_str!("../../fixtures/hook-event/valid-events.json");

/// The decision of the guard on `event`, without any input of a CLI agent.
fn judged(fixture: &Fixture, event: &Value) -> Decision {
    let home = ArganiHome::locate(Some(fixture.home().as_os_str()), None).unwrap();
    let text = |key: &str| event[key].as_str();
    let cwd = Path::new(text("cwd").unwrap());
    let actor = Actor {
        session: text("session"),
        caller: match text("caller").unwrap() {
            "main" => Caller::Main,
            _ => Caller::Subagent(text("callerAgent").unwrap()),
        },
    };
    match text("event").unwrap() {
        "before-write" => {
            let change = match text("tool").unwrap() {
                "write" => Change::Write(text("content")),
                _ => Change::Edit {
                    old: text("oldText"),
                    new: text("newText"),
                    all: event["replaceAll"].as_bool().unwrap(),
                },
            };
            let target = locate(&home, cwd, text("path").unwrap());
            judge_write(&home, &target, &actor, change)
        }
        "before-read" => judge_read(&home, cwd, text("path").unwrap()),
        _ => {
            let launcher = fixture.root.join("package/native/argani");
            let installation = Installation {
                home: Some(&home),
                user_home: Some(&fixture.root),
                launcher: Some(&launcher),
            };
            let shell = ShellEvent {
                command: text("command").unwrap(),
                cwd,
                actor,
            };
            let bound = || is_bound(&home, &shell.actor);
            match refuse_shell(&installation, &shell, &bound) {
                Some(refused) => refused,
                None if allows_shell(&installation, &shell) => Decision::Allow,
                None => Decision::None,
            }
        }
    }
}

// req: FR-HOK-001 AC 2
#[test]
fn decides_on_an_input_as_on_the_same_neutral_event() {
    let mut fixture = Fixture::new();
    fixture.claim("session-1", &[("argani:builder", None, &["build.md"])]);
    fixture
        .environment
        .push(("ARGANI_HOME", fixture.home().display().to_string()));
    // The paths of the fixtures, in this user folder.
    let web = fixture.root.join("web").display().to_string();
    let here = |text: &str| {
        text.replace("/work/web", &web)
            .replace("../home/", "../.argani/")
    };
    let expected: Value = serde_json::from_str(&here(EXPECTED)).unwrap();

    let mut decisions = std::collections::BTreeSet::new();
    for (name, event) in expected.as_object().unwrap() {
        let event_name = event["event"].as_str().unwrap();
        if !event_name.starts_with("before-") {
            continue;
        }
        let input = fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("tests/server/fixtures/hook-input/{name}.json")),
        )
        .unwrap();
        let expected = judged(&fixture, event);
        let denied_before = fixture.named("write-denied").len();

        let found = fixture.decision(event_name, &serde_json::from_str(&here(&input)).unwrap());

        let kind = found.as_ref().map(|(kind, _)| kind.as_str());
        let wanted = match &expected {
            Decision::Allow => Some("allow"),
            Decision::Deny(_) => Some("deny"),
            Decision::None => None,
        };
        assert_eq!(kind, wanted, "{name}: {found:?}");
        // The rule too, where the refusal is recorded.
        if let Decision::Deny(denial) = expected
            && denial.logged
        {
            let events = fixture.named("write-denied");
            assert_eq!(events.len(), denied_before + 1, "{name}");
            assert_eq!(events[denied_before]["rule"], denial.rule.name(), "{name}");
        }
        decisions.insert(wanted);
    }
    // Every kind of decision is among the fixtures.
    assert_eq!(decisions.len(), 3, "{decisions:?}");
}

// req: FR-HOK-001 AC 1
#[test]
fn records_the_fields_of_the_neutral_event_of_an_agent() {
    let mut fixture = Fixture::new();
    fixture.set_time("2026-12-12T09:30:00.000Z");
    let transcript = fixture.root.join("transcript.jsonl");
    fs::write(
        &transcript,
        include_str!("../../fixtures/hook-input/valid-transcript.jsonl"),
    )
    .unwrap();
    let expected: Value = serde_json::from_str(EXPECTED).unwrap();
    let inputs = [
        (
            "valid-agent-start",
            include_str!("../../fixtures/hook-input/valid-agent-start.json"),
        ),
        (
            "valid-agent-stop",
            include_str!("../../fixtures/hook-input/valid-agent-stop.json"),
        ),
    ];
    for (name, input) in inputs {
        let input = input.replace(
            "/work/web/transcript.jsonl",
            &transcript.display().to_string(),
        );
        let event = expected[name].as_object().unwrap();
        let event_name = event["event"].as_str().unwrap();

        fixture.hook(event_name, &serde_json::from_str(&input).unwrap());

        let recorded = fixture.named(event_name);
        assert_eq!(recorded.len(), 1, "{name}");
        // The event log leaves out who called and from where, and the text of the agent input.
        let kept = event.iter().filter(|(field, _)| {
            !matches!(
                field.as_str(),
                "caller" | "callerAgent" | "callerInstance" | "cwd" | "input"
            )
        });
        for (field, value) in kept {
            let key = if field == "time" { "ts" } else { field };
            assert_eq!(recorded[0].get(key), Some(value), "{name}: {field}");
        }
    }
}
