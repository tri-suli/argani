//! The hooks of the binary and the claim actions of the core on one claim.

use argani_core::factory::{SessionId, StartRequest, TaskClaim};
use argani_core::home::{self, ArganiHome, Event, History, Step, Timestamp};
use argani_platform::lock::{ActionLocks, Holder, Lock};

use super::*;

const BUILDER: &str = "argani:builder";

/// `Fixture::new` with a project that the registry reads, as the claim actions need it.
fn registered() -> Fixture {
    let fixture = Fixture::new();
    let web = fixture.root.join("web");
    let project = json!({"schemaVersion": 1, "name": "web", "prefix": "WEB", "paths": [web],
        "language": "indonesian", "verifyCommand": "npm test"});
    fixture.project(&project.to_string());
    fixture
}

/// The time `minute` minutes after `START`.
fn minute(minute: u64) -> String {
    format!(
        "2026-03-01T{:02}:{:02}:00.000Z",
        10 + minute / 60,
        minute % 60
    )
}

fn at(minutes: u64) -> std::time::SystemTime {
    let time: Timestamp = serde_json::from_value(json!(minute(minutes))).unwrap();
    time.time()
}

fn with_claim<T>(fixture: &Fixture, run: impl FnOnce(TaskClaim<'_>) -> T) -> T {
    let home = ArganiHome::locate(Some(fixture.home().as_os_str()), None).unwrap();
    let locks = ActionLocks::new(home.root());
    let holder = Holder {
        pid: std::process::id(),
        action: "claim test".to_owned(),
        task: None,
        session: None,
        since: START.to_owned(),
    };
    let task = home.find_task("WEB-12", None).unwrap();
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 12,
    };
    let guard = locks.acquire(&lock, &holder).unwrap();
    run(home.task_claim(&task, &guard))
}

fn request(cli_session: &str) -> StartRequest {
    StartRequest {
        agent_session: Some(cli_session.to_owned()),
        project_dir: None,
        takeover: false,
    }
}

#[test]
fn reports_a_run_with_the_end_and_the_tokens_that_the_hook_recorded() {
    let mut fixture = registered();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    fixture.set_time(&minute(5));
    let input = format!("Task folder: {}", fixture.task().display());
    let path = transcript(&fixture, "agent.jsonl", &input);
    fixture.hook("agent-stop", &agent_input(&fixture, BUILDER, Some(&path)));
    let stop = fixture.named("agent-stop")[0].clone();

    with_claim(&fixture, |claim| {
        claim.report_run(at(9), "o", 1, false).unwrap();
    });

    let history = History::read(&fixture.task()).unwrap();
    let Some(Event::Run(record)) = history.entries.last().map(|entry| &entry.event) else {
        panic!("{:?}", history.entries);
    };
    assert_eq!(record.ended_at.unwrap().time(), at(5));
    assert!(stop["tokens"]["total"].as_u64() > Some(0), "{stop}");
    assert_eq!(json!(record.tokens), stop["tokens"]);
}

#[test]
fn refuses_the_agents_of_a_claim_that_another_session_took_after_it_lapsed() {
    let mut fixture = registered();
    let first: String = with_claim(&fixture, |claim| {
        let session = claim.start(at(0), &request("s1")).unwrap().claim.session;
        let step = Step {
            role: "builder".to_owned(),
            agent: BUILDER.to_owned(),
            stage: "needs-build".to_owned(),
            revision: 1,
            ..Step::default()
        };
        let write = vec![fixture.file("build.md")];
        claim.start_run(at(0), &session, step, None, write).unwrap();
        session
    });
    let write = fixture.write(Some(BUILDER), &fixture.file("build.md"), "x");
    fixture.set_time(&minute(1));
    let own = fixture.decision("before-write", &write);
    assert_eq!(own.map(|(kind, _)| kind).as_deref(), Some("allow"));

    let second = with_claim(&fixture, |claim| {
        claim.start(at(32), &request("s2")).unwrap().claim.session
    });
    fixture.set_time(&minute(33));
    let found = fixture.decision("before-write", &write);

    assert_ne!(SessionId::parse(&second), SessionId::parse(&first));
    assert_eq!(found.map(|(kind, _)| kind).as_deref(), Some("deny"));
    assert_eq!(fixture.named("write-denied")[0]["rule"], "claim-not-held");
}

#[test]
fn keeps_the_claim_of_a_long_run_by_the_events_of_the_hooks() {
    let mut fixture = registered();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    let after_tool = fixture.input("s1", Some(BUILDER), json!({"tool_name": "Bash"}));

    for now in (2..=90).step_by(2) {
        fixture.set_time(&minute(now));
        fixture.hook("after-tool", &after_tool);
        // Another session, at these minutes and the one after them.
        if now == 50 || now == 84 {
            let taken = with_claim(&fixture, |claim| claim.start(at(now + 1), &request("s2")));
            assert!(
                matches!(taken, Err(home::Error::TaskBusy { .. })),
                "{now}: {taken:?}"
            );
        }
    }
}
