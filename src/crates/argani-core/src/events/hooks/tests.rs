//! The paths of the recorders that a hook call through the binary does not reach.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use super::*;
use crate::guard::testing::Fixture;

const AGENT: &str = "argani:builder";

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn agent(session: Option<&str>) -> AgentEvent<'_> {
    AgentEvent {
        session,
        agent: AGENT,
        instance: None,
    }
}

fn stop(fixture: &Fixture, session: Option<&str>, input: Option<String>) -> io::Result<()> {
    record_agent_stop(&fixture.home, SystemTime::now(), &agent(session), || {
        AgentEnd {
            input,
            tokens: None,
            status: "unknown",
        }
    })
}

fn logged(fixture: &Fixture) -> Vec<Value> {
    let Ok(entries) = fs::read_dir(fixture.home.root().join("events")) else {
        return Vec::new();
    };
    entries
        .flat_map(|entry| {
            let text = fs::read_to_string(entry.unwrap().path()).unwrap();
            let lines: Vec<Value> = text
                .lines()
                .map(|line| serde_json::from_str(line).unwrap())
                .collect();
            lines
        })
        .collect()
}

#[test]
fn leaves_the_task_open_without_a_usable_task_folder() {
    let fixture = Fixture::new();
    let outside = format!("Task folder: {}", fixture.project.display());

    stop(&fixture, None, Some("no key".to_owned())).unwrap();
    stop(&fixture, None, Some(outside)).unwrap();
    record_agent_start(&fixture.home, SystemTime::now(), &agent(None)).unwrap();

    let events = logged(&fixture);
    assert_eq!(events.len(), 3);
    assert!(events.iter().all(|event| event["task"].is_null()));
}

#[test]
fn reports_what_it_cannot_read_or_write() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[(AGENT, &[])]);
    let claim = fixture.home.claim_file("web", 12);
    let claims = claim.parent().unwrap().to_owned();
    let input = format!("Task folder: {}", fixture.task.display());
    // One minute after the claim of the fixture, so that it has not lapsed.
    let now = UNIX_EPOCH + Duration::from_secs(1_767_225_660);

    set_mode(&claims, 0o500);
    let activity = record_session_activity(&fixture.home, now, "s1");
    set_mode(&claim, 0o000);
    let named = stop(&fixture, None, Some(input.clone()));
    set_mode(&claim, 0o600);
    set_mode(&claims, 0o000);
    let listed = record_session_activity(&fixture.home, now, "s1");
    let started = record_agent_start(&fixture.home, now, &agent(Some("s1")));
    let stopped = stop(&fixture, Some("s1"), None);
    set_mode(&claims, 0o700);
    let projects = fixture.home.root().join("projects");
    set_mode(&projects, 0o000);
    let all = record_session_activity(&fixture.home, now, "s1");
    set_mode(&projects, 0o700);

    for outcome in [activity.map(drop), named, started, stopped] {
        assert!(outcome.is_err(), "{outcome:?}");
    }
    // A claim that cannot be read is no failure to record.
    for outcome in [listed, all] {
        assert!(matches!(outcome, Ok(Some(_))), "{outcome:?}");
    }
    let before = logged(&fixture).len();

    fs::write(&claim, "{").unwrap();
    stop(&fixture, None, Some(input)).unwrap();
    assert_eq!(logged(&fixture)[before]["run"], Value::Null);
}

#[test]
fn records_the_other_claims_when_one_cannot_be_read() {
    let fixture = Fixture::new();
    fixture.claim(Some("s1"), &[(AGENT, &[])]);
    let unreadable = fixture.home.claim_file("web", 11);
    fs::write(&unreadable, "{}").unwrap();
    set_mode(&unreadable, 0o000);
    let now = UNIX_EPOCH + Duration::from_secs(1_767_225_660);

    let activity = record_session_activity(&fixture.home, now, "s1");
    let started = record_agent_start(&fixture.home, now, &agent(Some("s1")));
    let guarded = crate::guard::session_claims(&fixture.home, "s1");
    set_mode(&unreadable, 0o600);

    assert!(matches!(activity, Ok(Some(_))), "{activity:?}");
    assert!(started.is_err() && guarded.is_err());
    assert!(fixture.home.activity_file("web", 12).exists());
    let events = logged(&fixture);
    assert_eq!((events.len(), &events[0]["run"]), (1, &json!(1)));
}

// req: FR-HOK-012 AC 2
#[test]
fn records_no_tokens_when_the_reader_gives_none() {
    let fixture = Fixture::new();

    stop(&fixture, None, None).unwrap();

    let events = logged(&fixture);
    assert_eq!(events[0]["event"], "agent-stop");
    assert_eq!(events[0].get("tokens"), Some(&Value::Null));
}
