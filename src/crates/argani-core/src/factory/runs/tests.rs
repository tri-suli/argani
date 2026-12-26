use std::fs;
use std::os::unix::fs::PermissionsExt;

use argani_messages::key;
use serde_json::{Value, json};

use super::*;
use crate::events::{Envelope, Source};
use crate::factory::testing::{Fixture, at, fixture, request, step, task_lock};
use crate::factory::{Report, TaskClaim};
use crate::home::Event;
use crate::home::{Error, Outcome, RunRecord, Tokens};

fn tokens(input: u64) -> Value {
    json!({"input": input, "output": 0, "cacheCreation": 0, "cacheRead": 0, "total": input})
}

fn counted(input: u64) -> Tokens {
    Tokens {
        input,
        output: 0,
        cache_creation: 0,
        cache_read: 0,
        total: input,
    }
}

fn records(fixture: &Fixture) -> Vec<RunRecord> {
    let runs = fixture
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Run(record) => Some(*record),
            _ => None,
        });
    runs.collect()
}

/// A claim of CLI session `a` taken at minute 0.
fn claimed<'a>(claim: &TaskClaim<'a>) -> String {
    claim.start(at(0), &request("a")).unwrap().claim.session
}

fn run(claim: &TaskClaim<'_>, minutes: u64, session: &str, role: &str) -> u32 {
    let write = vec!["/h/review.md".to_owned()];
    let model = Some("opus".to_owned());
    claim
        .start_run(at(minutes), session, step(role), model, write)
        .unwrap()
        .run
}

// req: FR-BRD-014 AC 4
#[test]
fn returns_the_running_run_for_the_same_step() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    let mut first = step("verifier");
    first.criteria = Some(vec!["AC-2".to_owned(), "AC-1".to_owned()]);
    first.paths = Some(vec!["web/**".to_owned(), "api/**".to_owned()]);
    let mut same = first.clone();
    same.criteria = Some(vec!["AC-1".to_owned(), "AC-2".to_owned()]);
    same.paths = Some(vec!["api/**".to_owned(), "web/**".to_owned()]);
    let start = |step| {
        claim
            .start_run(at(1), &session, step, None, Vec::new())
            .unwrap()
    };

    let one = start(first.clone());
    let two = start(same);

    assert_eq!((one.run, one.return_count), (1, 1));
    assert_eq!((two.run, two.return_count), (1, 2));
    assert_eq!(fixture.claim().running_agents.len(), 1);
    assert_eq!(fixture.claim().running_agents[0].return_count, 2);
    let others = [
        Step {
            mode: Some("plan".to_owned()),
            ..first.clone()
        },
        Step {
            criteria: None,
            ..first.clone()
        },
        Step {
            revision: 1,
            ..first
        },
    ];
    assert_eq!(others.map(|step| start(step).run), [2, 3, 4]);
}

// req: FR-BRD-014 AC 7
#[test]
fn stops_at_the_fourth_return_of_a_run_that_never_reported() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    for _ in 0..3 {
        run(&claim, 1, &session, "builder");
    }
    let before = fixture.events();

    let refused = claim.start_run(at(2), &session, step("builder"), None, Vec::new());

    assert!(
        matches!(
            refused,
            Err(Error::SubagentLimitReached { run: 1, count: 3 })
        ),
        "{refused:?}"
    );
    assert_eq!(
        refused.err().and_then(|e| e.key()),
        Some(key::SUBAGENT_LIMIT_REACHED)
    );
    assert_eq!(fixture.claim().running_agents[0].return_count, 3);
    assert_eq!(fixture.events(), before);

    claim.start(at(3), &request("a")).unwrap();
    assert_eq!(records(&fixture)[0].outcome, Outcome::Abandoned);
    let next = claim
        .start_run(at(4), &session, step("builder"), None, Vec::new())
        .unwrap();
    assert_eq!((next.run, next.return_count), (2, 1));
}

// req: FR-BRD-014 AC 2
#[test]
fn gives_reviewers_that_end_in_reverse_order_their_own_tokens() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    let reviewer = |scope: &str| Step {
        scope: Some(scope.to_owned()),
        ..step("reviewer")
    };
    for scope in ["code", "ux"] {
        claim
            .start_run(at(1), &session, reviewer(scope), None, Vec::new())
            .unwrap();
    }
    fixture.agent_stop(2, 2, tokens(20));
    fixture.agent_stop(3, 1, tokens(10));

    for number in [2, 1] {
        claim.report_run(at(4), &session, number, false).unwrap();
    }

    let found: Vec<_> = records(&fixture)
        .into_iter()
        .map(|record| (record.run.step.scope, record.tokens))
        .collect();
    assert_eq!(
        found,
        [
            (Some("ux".to_owned()), Some(counted(20))),
            (Some("code".to_owned()), Some(counted(10))),
        ]
    );
}

#[test]
fn records_one_entry_from_the_last_stop_line_of_the_run() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    // Before the run started, so it belongs to another claim of the same number.
    fixture.agent_stop(0, 1, tokens(99));
    run(&claim, 1, &session, "builder");
    fixture.agent_stop(2, 1, tokens(5));
    fixture.agent_stop(3, 1, tokens(8));
    fixture.agent_stop(3, 7, tokens(99));
    let event_file = fixture.home.root().join("events/2026-12-05.jsonl");
    let mut content = fs::read(&event_file).unwrap();
    content.extend(b"{\"cut\n");
    content.extend(
        b"{\"ts\":\"2026-12-05T10:04:00.000Z\",\"event\":\"agent-stop\",\"project\":\"api\",\"task\":\"WEB-1\",\"run\":1}\n",
    );
    fs::write(&event_file, content).unwrap();
    claim.wait(at(4), &session, at(9)).unwrap();

    let report = claim.report_run(at(5), &session, 1, true).unwrap();
    let again = claim.report_run(at(6), &session, 1, false).unwrap();

    assert_eq!(report, Report::Recorded { skipped_lines: 1 });
    assert_eq!(again, Report::AlreadyRecorded);
    let records = records(&fixture);
    assert_eq!(records.len(), 1);
    let record = &records[0];
    assert_eq!(record.tokens, Some(counted(8)));
    assert_eq!(record.ended_at, Some(at(3).into()));
    assert_eq!(record.duration_ms, Some(120_000));
    assert_eq!(
        (record.outcome, record.invocation_failed),
        (Outcome::Ended, true)
    );
    assert_eq!(record.session, session);
    assert_eq!(record.run.model.as_deref(), Some("opus"));
    let after = fixture.claim();
    assert!(after.running_agents.is_empty() && !after.waiting);
    assert_eq!(after.last_activity(), at(5).into());
}

#[test]
fn takes_the_end_of_the_line_and_leaves_tokens_empty_without_one() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    run(&claim, 1, &session, "builder");
    run(&claim, 1, &session, "verifier");
    let envelope = Envelope {
        event: "agent-stop",
        source: Source::Hook,
        session: Some("a"),
        project: Some("web"),
        task: Some("WEB-1"),
    };
    let fields = json!({"run": 1, "tokens": {"input": 1}, "endedAt": "2026-12-05T10:02:00.000Z"});
    let fields = fields.as_object().cloned().unwrap();
    fixture.home.write_event(at(3), &envelope, fields).unwrap();

    claim.report_run(at(4), &session, 1, false).unwrap();
    // The clock went back below the start of the run.
    claim.report_run(at(0), &session, 2, false).unwrap();

    let records = records(&fixture);
    assert_eq!(records[0].ended_at, Some(at(2).into()));
    assert_eq!(records[0].tokens, None);
    assert_eq!(records[1].ended_at, Some(at(0).into()));
    assert_eq!(records[1].duration_ms, Some(0));
}

// req: FR-BRD-014 AC 9
#[test]
fn records_the_report_of_a_lapsed_claim_without_reviving_it() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    run(&claim, 0, &session, "builder");

    claim.report_run(at(35), &session, 1, false).unwrap();

    assert_eq!(records(&fixture)[0].outcome, Outcome::Ended);
    assert!(fixture.claim().running_agents.is_empty());
    assert_eq!(fixture.claim().last_activity(), at(0).into());
    claim.resume(at(36), &session, None).unwrap();
    assert!(matches!(
        fixture.events().last(),
        Some(Event::Claim {
            action: crate::home::ClaimAction::Acquire,
            ..
        })
    ));
    assert_eq!(records(&fixture).len(), 1);
}

// req: FR-BRD-014 AC 3
#[test]
fn abandons_the_runs_of_a_dead_session_when_the_claim_is_taken_again() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    run(&claim, 1, &session, "builder");

    let next = claim.start(at(40), &request("b")).unwrap().claim;

    let records = records(&fixture);
    assert_eq!(records.len(), 1);
    assert_eq!(records[0].outcome, Outcome::Abandoned);
    assert_eq!((records[0].ended_at, records[0].tokens), (None, None));
    assert_eq!(records[0].session, session);
    assert!(next.running_agents.is_empty());
    let late = claim.report_run(at(41), &next.session, 1, false).unwrap();
    assert_eq!(late, Report::Abandoned);
}

#[test]
fn abandons_the_runs_of_an_older_revision() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    run(&claim, 1, &session, "builder");
    let revised = Step {
        revision: 1,
        ..step("verifier")
    };
    claim
        .start_run(at(1), &session, revised, None, Vec::new())
        .unwrap();

    claim.abandon_outdated(at(2), &session, 1).unwrap();

    assert_eq!(records(&fixture)[0].run.run, 1);
    assert_eq!(records(&fixture).len(), 1);
    assert_eq!(run(&claim, 3, &session, "builder"), 3);
}

#[test]
fn drops_a_run_that_a_stop_left_in_both_files() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    run(&claim, 1, &session, "builder");
    let stopped = serde_json::to_string(&fixture.claim()).unwrap();
    claim.report_run(at(2), &session, 1, false).unwrap();

    fixture.write_claim_file(&stopped);
    claim.release(at(3), &session).unwrap();
    assert_eq!(records(&fixture).len(), 1);

    fixture.write_claim_file(&stopped);
    assert_eq!(run(&claim, 3, &session, "builder"), 2);
    assert_eq!(fixture.claim().running_agents.len(), 1);
}

#[test]
fn refuses_a_run_to_a_session_without_the_claim() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let start = |session: &str| claim.start_run(at(1), session, step("builder"), None, Vec::new());
    assert!(matches!(start("s"), Err(Error::TaskNotClaimed { .. })));
    let absent = claim.report_run(at(1), "s", 1, false).unwrap();
    assert_eq!(absent, Report::NotRunning);
    let session = claimed(&claim);
    let unknown = claim.report_run(at(1), &session, 1, false).unwrap();
    assert_eq!(unknown, Report::NotRunning);

    assert!(matches!(start("other"), Err(Error::TaskBusy { .. })));
    assert!(matches!(
        claim.report_run(at(1), "other", 1, false),
        Err(Error::TaskBusy { .. })
    ));
    assert!(matches!(
        claim.report_run(at(60), "other", 1, false),
        Err(Error::TaskBusy { .. })
    ));
    assert!(matches!(
        claim.start_run(at(60), &session, step("builder"), None, Vec::new()),
        Err(Error::TaskNotClaimed { .. })
    ));
    assert!(matches!(
        claim.abandon_outdated(at(60), &session, 1),
        Err(Error::TaskNotClaimed { .. })
    ));
}

#[test]
fn takes_the_next_number_from_the_event_log_when_the_claim_file_was_lost() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    run(&claim, 1, &session, "builder");
    fixture.agent_stop(2, 4, Value::Null);
    fixture.write_claim_file("{");

    claim.resume(at(3), &session, None).unwrap();

    assert_eq!(run(&claim, 3, &session, "builder"), 5);
}

#[test]
fn finds_the_lost_numbers_of_an_earlier_day() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    claimed(&claim);
    fixture.agent_stop(2, 4, Value::Null);
    fs::remove_file(fixture.home.claim_file("web", 1)).unwrap();
    let next_day = 2 * 24 * 60;

    claim.start(at(next_day), &request("b")).unwrap();

    let session = fixture.claim().session;
    assert_eq!(run(&claim, next_day, &session, "builder"), 5);
}

#[test]
fn does_not_look_in_the_event_log_when_a_lapsed_claim_is_taken() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    claimed(&claim);
    fixture.agent_stop(2, 4, Value::Null);
    let next_day = 2 * 24 * 60;

    claim.start(at(next_day), &request("b")).unwrap();

    let session = fixture.claim().session;
    assert_eq!(run(&claim, next_day, &session, "builder"), 1);
}

#[test]
fn still_knows_the_lost_numbers_after_the_next_release() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    fixture.agent_stop(2, 4, Value::Null);
    fs::remove_file(fixture.home.claim_file("web", 1)).unwrap();
    claim.resume(at(3), &session, None).unwrap();
    claim.release(at(4), &session).unwrap();

    let next = claimed(&claim);

    assert_eq!(run(&claim, 5, &next, "builder"), 5);
}

/// An `agent-stop` line that names `project` and `task`.
fn stop_of(fixture: &Fixture, minutes: u64, project: &str, task: &str, run: u32) {
    let envelope = Envelope {
        event: "agent-stop",
        source: Source::Hook,
        session: Some("a"),
        project: Some(project),
        task: Some(task),
    };
    let fields = json!({"run": run, "tokens": tokens(7)});
    let fields = fields.as_object().cloned().unwrap();
    assert!(
        fixture
            .home
            .write_event(at(minutes), &envelope, fields)
            .unwrap()
    );
}

#[test]
fn takes_nothing_from_the_lines_of_another_task_or_project() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    run(&claim, 1, &session, "builder");
    stop_of(&fixture, 2, "web", "WEB-2", 1);
    stop_of(&fixture, 2, "api", "WEB-1", 1);

    claim.report_run(at(3), &session, 1, false).unwrap();

    assert_eq!(records(&fixture)[0].tokens, None);
    stop_of(&fixture, 3, "web", "WEB-2", 8);
    stop_of(&fixture, 3, "api", "WEB-1", 9);
    fs::remove_file(fixture.home.claim_file("web", 1)).unwrap();
    claim.resume(at(4), &session, None).unwrap();
    assert_eq!(run(&claim, 4, &session, "builder"), 2);
}

#[test]
fn takes_nothing_from_a_stop_line_older_than_the_run() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    fixture.agent_stop(1, 1, tokens(99));
    run(&claim, 2, &session, "builder");

    claim.report_run(at(3), &session, 1, false).unwrap();

    let record = &records(&fixture)[0];
    assert_eq!((record.tokens, record.ended_at), (None, Some(at(3).into())));
}

#[test]
fn does_not_look_in_the_event_log_after_a_release() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    claim.release(at(1), &session).unwrap();
    fixture.agent_stop(2, 4, Value::Null);

    claim.resume(at(3), &session, None).unwrap();

    assert_eq!(run(&claim, 3, &session, "builder"), 1);
}

#[test]
fn goes_on_without_the_event_log_and_reports_an_unusable_history() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claimed(&claim);
    run(&claim, 1, &session, "builder");
    let history = fixture.task.folder.join("history.jsonl");
    let claims = fixture.home.project_folder("web").join("claims");
    let mode = |path: &std::path::Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let event_file = fixture.home.root().join("events/2026-12-05.jsonl");
    fs::create_dir(&event_file).unwrap();
    let report = claim.report_run(at(2), &session, 1, false).unwrap();
    assert!(
        matches!(
            report,
            Report::Recorded {
                skipped_lines: 1,
                ..
            }
        ),
        "{report:?}"
    );
    fs::remove_file(fixture.home.claim_file("web", 1)).unwrap();
    let session = claim.start(at(2), &request("a")).unwrap().claim.session;
    // The claim file was lost, so a new number looks in the event log.
    let second = run(&claim, 2, &session, "builder");
    assert_eq!(second, 2);

    mode(&history, 0o400);
    assert!(claim.report_run(at(3), &session, second, false).is_err());
    assert!(claim.abandon_outdated(at(3), &session, 9).is_err());
    assert!(claim.start(at(50), &request("a")).is_err());
    assert!(claim.release(at(3), &session).is_err());
    mode(&history, 0o000);
    assert!(claim.report_run(at(3), &session, second, false).is_err());
    assert!(claim.abandon_outdated(at(3), &session, 9).is_err());
    assert!(
        claim
            .start_run(at(3), &session, step("builder"), None, Vec::new())
            .is_err()
    );
    assert!(
        claim
            .start_run(at(3), "other", step("x"), None, Vec::new())
            .is_err()
    );
    mode(&history, 0o600);
    assert!(claim.start(at(3), &request("a")).is_ok());

    let third = run(&claim, 4, &session, "verifier");
    mode(&history, 0o400);
    assert!(claim.start(at(5), &request("a")).is_err());
    mode(&history, 0o600);
    mode(&claims, 0o500);
    assert!(claim.report_run(at(5), &session, third, false).is_err());
    mode(&claims, 0o700);
}

#[test]
fn does_not_reuse_run_numbers_after_the_release_of_an_unreadable_claim() {
    for damage in [Some("{"), None] {
        let fixture = fixture();
        let lock = task_lock(&fixture.locks);
        let claim = fixture.home.task_claim(&fixture.task, &lock);
        let session = claimed(&claim);
        fixture.agent_stop(2, 4, Value::Null);
        let file = fixture.home.claim_file("web", 1);
        match damage {
            Some(content) => fixture.write_claim_file(content),
            None => fs::remove_file(file).unwrap(),
        }

        claim.release(at(3), &session).unwrap();

        assert!(matches!(
            &fixture.events()[1..],
            [
                Event::Notice { key, criteria: None },
                Event::Claim {
                    action: crate::home::ClaimAction::Release,
                    ..
                }
            ] if key == key::TASK_DATA_INVALID.name()
        ));
        let next = claimed(&claim);
        assert_eq!(run(&claim, 5, &next, "builder"), 5, "{damage:?}");
    }
}
