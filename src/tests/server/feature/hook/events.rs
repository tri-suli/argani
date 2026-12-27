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

/// `text` of a fixture, with the paths of the user folder of `fixture`.
fn here(fixture: &Fixture, text: &str) -> String {
    text.replace("/work/web", &fixture.root.join("web").display().to_string())
        .replace("../home/", "../.argani/")
}

/// The neutral events of the fixtures by name.
fn expected(fixture: &Fixture) -> Value {
    serde_json::from_str(&here(fixture, EXPECTED)).unwrap()
}

/// The input of Claude Code for the neutral event `name`.
fn input(fixture: &Fixture, name: &str) -> Value {
    let file = format!("tests/server/fixtures/hook-input/{name}.json");
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap();
    serde_json::from_str(&here(fixture, &text)).unwrap()
}

/// Where the input of `agent-stop` says that the transcript is.
fn write_transcript(fixture: &Fixture) {
    let content = include_str!("../../fixtures/hook-input/valid-transcript.jsonl");
    fs::write(fixture.root.join("web/transcript.jsonl"), content).unwrap();
}

// req: FR-HOK-001 AC 2
#[test]
fn decides_on_an_input_as_on_the_same_neutral_event() {
    let mut fixture = Fixture::new();
    fixture.claim("session-1", &[("argani:builder", None, &["build.md"])]);
    fixture
        .environment
        .push(("ARGANI_HOME", fixture.home().display().to_string()));

    let mut decisions = std::collections::BTreeSet::new();
    for (name, event) in expected(&fixture).as_object().unwrap() {
        let event_name = event["event"].as_str().unwrap();
        if !event_name.starts_with("before-") {
            continue;
        }
        let expected = judged(&fixture, event);
        let denied_before = fixture.named("write-denied").len();

        let found = fixture.decision(event_name, &input(&fixture, name));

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
    write_transcript(&fixture);
    let expected = expected(&fixture);
    for name in ["valid-agent-start", "valid-agent-stop"] {
        let event = expected[name].as_object().unwrap();
        let event_name = event["event"].as_str().unwrap();

        fixture.hook(event_name, &input(&fixture, name));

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

// req: FR-HOK-001 AC 1
#[test]
fn records_the_time_of_every_neutral_event_that_leaves_a_record() {
    let mut fixture = Fixture::new();
    fixture.claim("session-1", &[("argani:builder", None, &["build.md"])]);
    let claim = fs::read_to_string(fixture.claim_file()).unwrap();
    // Active two minutes before the events, so that each of them is recorded.
    let claim = claim.replace(START, "2026-12-12T09:28:00.000Z");
    fs::write(fixture.claim_file(), claim).unwrap();
    write_transcript(&fixture);
    let mut denied = 0;

    for (name, event) in expected(&fixture).as_object().unwrap() {
        let event_name = event["event"].as_str().unwrap();
        fixture.set_time(event["time"].as_str().unwrap_or("2026-12-12T09:30:00.000Z"));

        fixture.hook(event_name, &input(&fixture, name));

        // These two record nothing, so no time of them can be seen.
        if matches!(event_name, "before-read" | "session-start") {
            assert!(!fixture.activity_file().exists(), "{name}");
            continue;
        }
        let activity = fs::read(fixture.activity_file()).unwrap();
        let activity: Value = serde_json::from_slice(&activity).unwrap();
        assert_eq!(activity["at"], event["time"], "{name}");
        for recorded in &fixture.named("write-denied")[denied..] {
            assert_eq!(recorded["ts"], event["time"], "{name}");
            denied += 1;
        }
        fs::remove_file(fixture.activity_file()).unwrap();
    }
    assert!(denied > 0);
}
