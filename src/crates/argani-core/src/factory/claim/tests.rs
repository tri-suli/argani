use std::fs;
use std::os::unix::fs::PermissionsExt;

use argani_messages::key;
use serde_json::json;

use super::*;
use crate::factory::testing::{Fixture, at, fixture, found, request, step, task_lock};
use crate::home::testing::{
    PROCESS_INDEX, directory, patient_locks, register, run_together, wait_for_start,
};
use crate::home::testing::{holder, home, locks};
use crate::home::{ArganiHome, Event, History};
use crate::home::{ClaimAction, Error, NewLink, NewTask, Outcome, PreviousClaim, Timestamp};

fn claim_entries(fixture: &Fixture) -> Vec<(ClaimAction, String, Option<PreviousClaim>)> {
    fixture
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Claim {
                action,
                session,
                previous,
            } => Some((action, session, previous)),
            _ => None,
        })
        .collect()
}

fn previous(session: &str, minutes: u64) -> Option<PreviousClaim> {
    Some(PreviousClaim {
        previous_session: session.to_owned(),
        previous_last_activity_at: at(minutes).into(),
    })
}

fn abandoned_runs(fixture: &Fixture) -> Vec<u32> {
    let runs = fixture
        .events()
        .into_iter()
        .filter_map(|event| match event {
            Event::Run(record) if record.outcome == Outcome::Abandoned => Some(record.run.run),
            _ => None,
        });
    runs.collect()
}

fn takeover(agent_session: &str) -> StartRequest {
    StartRequest {
        takeover: true,
        ..request(agent_session)
    }
}

#[test]
fn gives_each_session_a_new_identity() {
    let session = new_session().unwrap();

    assert_eq!(session.len(), 32);
    assert!(session.bytes().all(|byte| byte.is_ascii_hexdigit()));
    assert_ne!(session, new_session().unwrap());
}

#[test]
fn records_a_takeover_with_the_claim_that_it_ended() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);

    let first = claim.start(at(0), &request("a")).unwrap().claim;
    let second = claim.start(at(5), &takeover("b")).unwrap().claim;

    assert_eq!(
        claim_entries(&fixture),
        [
            (ClaimAction::Acquire, first.session.clone(), None),
            (
                ClaimAction::Takeover,
                second.session.clone(),
                previous(&first.session, 0)
            ),
        ]
    );
    assert_eq!(fixture.claim(), second);
    assert_eq!(second.hook_checked(), second.claimed_at);
}

#[test]
fn keeps_the_point_of_the_hook_check_until_a_step_moves_it() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    assert_eq!(fixture.claim().hook_checked_at, Some(at(0).into()));

    assert!(claim.wait(at(1), &session, at(61)).unwrap());
    assert!(claim.renew(at(2), &session).unwrap());
    claim.start(at(3), &request("a")).unwrap();
    assert_eq!(fixture.claim().hook_checked(), at(0).into());
    assert_eq!(fixture.claim().last_activity(), at(3).into());

    assert!(claim.set_hook_checked(at(4), &session).unwrap());
    assert_eq!(fixture.claim().hook_checked(), at(4).into());
    assert_eq!(fixture.claim().last_activity(), at(3).into());

    // The same session getting its lapsed claim back keeps it, a stranger starts over.
    let again = claim.start(at(60), &request("a")).unwrap().claim;
    assert_eq!(again.hook_checked(), at(4).into());
    let resumed = claim.resume(at(120), &again.session, None).unwrap().claim;
    assert_eq!(resumed.hook_checked(), at(4).into());
    assert_eq!(resumed.agent_session.as_deref(), Some("a"));
    let other = claim.start(at(180), &request("b")).unwrap().claim;
    assert_eq!(other.hook_checked(), at(180).into());

    let without_field = Claim {
        hook_checked_at: None,
        ..other
    };
    assert_eq!(without_field.hook_checked(), at(180).into());
}

#[test]
fn has_one_definition_of_a_held_a_skewed_and_a_waiting_claim() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(100), &request("a")).unwrap().claim.session;
    let held = fixture.claim();
    let second = std::time::Duration::from_secs(1);

    assert!(held.is_held(at(130)) && !held.is_held(at(130) + second));
    assert!(held.is_held(at(95)) && !held.is_held(at(95) - second));
    assert!(held.is_clock_skewed(at(95) - second) && !held.is_clock_skewed(at(95)));
    assert!(!held.is_clock_skewed(at(200)));
    assert!(!held.is_waiting(at(100)));

    assert!(claim.wait(at(101), &session, at(102)).unwrap());
    let waiting = fixture.claim();
    assert!(waiting.is_waiting(at(101) + 10 * second));
    assert!(!waiting.is_waiting(at(101) + 11 * second));
    assert!(waiting.is_waiting(at(101) - second));
    let brief = Claim {
        wait_until: Some(at(101).into()),
        ..waiting.clone()
    };
    assert!(brief.is_waiting(at(101)) && !brief.is_waiting(at(101) + second));

    assert!(claim.renew(at(102), &session).unwrap());
    assert!(!fixture.claim().waiting && fixture.claim().wait_until.is_none());
}

#[test]
fn changes_nothing_for_a_lapsed_claim_or_another_session() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    assert!(!claim.renew(at(0), "a").unwrap());
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    let before = fixture.claim();

    assert!(!claim.renew(at(31), &session).unwrap());
    assert!(!claim.wait(at(31), &session, at(40)).unwrap());
    assert!(!claim.renew(at(1), "other").unwrap());
    assert!(!claim.set_hook_checked(at(1), "other").unwrap());

    assert_eq!(fixture.claim(), before);
}

#[test]
fn refuses_another_session_while_the_hooks_of_a_long_run_keep_the_claim() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();
    for minute in 1..=40 {
        fixture
            .home
            .record_activity("web", 1, Some("a"), at(minute))
            .unwrap();
    }

    let refused = claim.start(at(40), &request("b"));

    assert!(
        matches!(
            &refused,
            Err(Error::TaskBusy { claimed_at, last_activity, .. })
                if *claimed_at == at(0).into() && *last_activity == at(40).into()
        ),
        "{refused:?}"
    );
    assert_eq!(refused.err().and_then(|e| e.key()), Some(key::TASK_BUSY));
}

#[test]
fn stops_the_old_session_after_a_takeover_even_when_the_claim_was_released() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let first = claim.start(at(0), &request("a")).unwrap().claim.session;
    let second = claim.start(at(1), &takeover("b")).unwrap().claim.session;

    let while_held = claim.resume(at(2), &first, None);
    claim.release(at(3), &second).unwrap();
    let after_release = claim.resume(at(4), &first, None);
    let release = claim.release(at(4), &first);

    for refused in [while_held.map(drop), after_release.map(drop), release] {
        assert!(
            matches!(&refused, Err(Error::TaskTakenOver { time, .. }) if *time == at(1).into()),
            "{refused:?}"
        );
    }
    assert!(!fixture.has_claim());
    assert_eq!(claim_entries(&fixture).len(), 3);
}

#[test]
fn lets_a_step_take_a_claim_that_nobody_holds() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);

    let taken = claim.resume(at(0), "s", Some("a")).unwrap().claim;
    let kept = claim.resume(at(1), "s", None).unwrap().claim;
    assert_eq!(kept, taken);
    assert_eq!(taken.agent_session, None);

    let busy = claim.resume(at(2), "t", None);
    assert!(matches!(busy, Err(Error::TaskBusy { .. })));

    // Another session takes the lapsed claim; the old one may take it back later.
    let other = claim.resume(at(40), "t", None).unwrap().claim;
    assert_eq!(other.hook_checked(), at(40).into());
    claim.release(at(41), "t").unwrap();
    claim.resume(at(42), "s", None).unwrap();
    assert_eq!(
        claim_entries(&fixture),
        [
            (ClaimAction::Acquire, "s".to_owned(), None),
            (ClaimAction::Acquire, "t".to_owned(), previous("s", 0)),
            (ClaimAction::Release, "t".to_owned(), None),
            (ClaimAction::Acquire, "s".to_owned(), None),
        ]
    );
}

#[test]
fn reuses_the_claim_of_the_same_cli_session_and_gives_its_runs_up() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();

    let again = claim.start(at(1), &request("a")).unwrap().claim;

    assert_eq!(again.session, session);
    assert_eq!(claim_entries(&fixture).len(), 1);
    assert_eq!(abandoned_runs(&fixture), [1]);
    assert!(fixture.claim().running_agents.is_empty());
}

// req: FR-BRD-013 AC 7
#[test]
fn writes_the_activity_at_most_once_a_minute() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();
    let step = std::time::Duration::from_millis(610);

    let written = (0..100)
        .filter(|call| {
            let now = at(1) + step * *call;
            fixture
                .home
                .record_activity("web", 1, Some("a"), now)
                .unwrap()
        })
        .count();

    assert_eq!(written, 2);
}

#[test]
fn never_overwrites_an_activity_file_of_a_newer_schema() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();
    let file = fixture.home.activity_file("web", 1);
    let newer = r#"{"schemaVersion":2,"seenAt":"later"}"#;
    fs::write(&file, newer).unwrap();

    let written = fixture.home.record_activity("web", 1, Some("a"), at(1));

    assert!(!written.unwrap());
    assert_eq!(fs::read_to_string(&file).unwrap(), newer);
}

// req: FR-BRD-013 AC 8
#[test]
fn keeps_the_claim_of_the_new_session_while_the_old_one_still_has_events() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    claim.start(at(0), &request("a")).unwrap();
    let session = claim.start(at(1), &takeover("b")).unwrap().claim.session;
    claim
        .start_run(at(1), &session, step("builder"), None, Vec::new())
        .unwrap();

    for minute in 2..=46 {
        let old = fixture
            .home
            .record_activity("web", 1, Some("a"), at(minute));
        assert!(!old.unwrap());
        fixture
            .home
            .record_activity("web", 1, Some("b"), at(minute))
            .unwrap();
    }

    assert!(fixture.claim().is_held(at(46)));
    let activity = fs::read_to_string(fixture.home.activity_file("web", 1)).unwrap();
    assert!(activity.contains("\"agentSession\":\"b\""), "{activity}");
}

#[test]
fn records_activity_only_for_a_running_agent_of_a_readable_claim() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let record = || fixture.home.record_activity("web", 1, Some("a"), at(1));
    assert!(!record().unwrap());
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    assert!(!record().unwrap());
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();

    let activity = fixture.home.activity_file("web", 1);
    fs::create_dir(&activity).unwrap();
    assert!(record().is_err());
    fs::remove_dir(&activity).unwrap();
    fs::write(&activity, "{").unwrap();
    assert!(record().unwrap());
    fs::remove_file(fixture.home.claim_file("web", 1)).unwrap();
    fs::create_dir(fixture.home.claim_file("web", 1)).unwrap();
    assert!(matches!(record(), Err(Error::Io { .. })));
}

#[test]
fn needs_a_takeover_for_a_claim_without_a_cli_session() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    claim.start(at(0), &StartRequest::default()).unwrap();

    let refused = claim.start(at(1), &StartRequest::default());
    let taken = claim.start(
        at(2),
        &StartRequest {
            takeover: true,
            ..StartRequest::default()
        },
    );

    assert!(matches!(refused, Err(Error::TaskBusy { .. })));
    assert!(taken.is_ok());
}

#[test]
fn keeps_the_latest_project_folder_of_the_start() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let start = |minutes, project_dir: Option<&str>| {
        let request = StartRequest {
            project_dir: project_dir.map(str::to_owned),
            ..request("a")
        };
        claim.start(at(minutes), &request).unwrap();
        fs::read_to_string(fixture.home.claim_file("web", 1)).unwrap()
    };

    assert!(start(0, Some("/tmp/mono/web")).contains("\"projectDir\":\"/tmp/mono/web\""));
    assert!(start(1, Some("/tmp/mono")).contains("\"projectDir\":\"/tmp/mono\""));
    assert!(!start(2, None).contains("projectDir"));
}

#[test]
fn abandons_a_run_that_reached_the_limit_before_the_release() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    let run = |minutes, session: &str| {
        claim.start_run(at(minutes), session, step("builder"), None, Vec::new())
    };
    for minute in 1..=3 {
        run(minute, &session).unwrap();
    }
    assert!(run(4, &session).is_err());

    claim.release(at(5), &session).unwrap();

    assert!(!fixture.has_claim());
    let events = fixture.events();
    assert!(matches!(&events[1], Event::Run(record) if record.outcome == Outcome::Abandoned));
    assert!(matches!(
        &events[2],
        Event::Claim {
            action: ClaimAction::Release,
            ..
        }
    ));
    let next = claim.start(at(6), &request("a")).unwrap().claim.session;
    assert_eq!(run(6, &next).unwrap().run, 2);
}

#[test]
fn releases_once_and_never_the_claim_of_another_session() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;

    assert!(matches!(
        claim.release(at(1), "other"),
        Err(Error::TaskBusy { .. })
    ));
    // An activity file of a newer schema goes with the claim, unread.
    let activity = fixture.home.activity_file("web", 1);
    fs::write(&activity, r#"{"schemaVersion":2}"#).unwrap();
    claim.release(at(2), &session).unwrap();
    assert!(!activity.exists());
    let before = fixture.entries();
    claim.release(at(3), &session).unwrap();
    assert_eq!(fixture.entries(), before);

    // A claim file that somebody removed by hand is released in the history.
    let session = claim.start(at(4), &request("a")).unwrap().claim.session;
    fs::remove_file(fixture.home.claim_file("web", 1)).unwrap();
    claim.release(at(5), &session).unwrap();
    assert_eq!(
        claim_entries(&fixture).last(),
        Some(&(ClaimAction::Release, session, None))
    );
}

#[test]
fn takes_a_damaged_claim_over_and_leaves_a_newer_one_alone() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);

    for content in ["{", "{\"schemaVersion\":1}", "\u{0}"] {
        fixture.write_claim_file(content);
        assert_eq!(
            fixture.home.read_claim("web", 1).unwrap(),
            ClaimFile::Damaged
        );
        let started = claim.start(at(0), &request("a")).unwrap();
        assert!(started.damaged);
        fs::remove_file(fixture.home.claim_file("web", 1)).unwrap();
    }

    fixture.write_claim_file("{\"schemaVersion\":2,\"later\":true}");
    assert_eq!(
        fixture.home.read_claim("web", 1).unwrap(),
        ClaimFile::Newer(2)
    );
    let results = [
        claim.start(at(0), &takeover("a")).map(drop),
        claim.resume(at(0), "s", None).map(drop),
        claim.release(at(0), "s"),
        claim.renew(at(0), "s").map(drop),
        claim
            .start_run(at(0), "s", step("builder"), None, Vec::new())
            .map(drop),
        claim.report_run(at(0), "s", 1, false).map(drop),
    ];
    for result in results {
        assert!(matches!(
            result,
            Err(Error::HomeSchemaNewer { found: 2, .. })
        ));
    }
    assert!(!fixture.home.record_activity("web", 1, None, at(0)).unwrap());
}

#[test]
fn keeps_the_fields_of_a_newer_claim_of_the_same_version() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    let mut value = serde_json::to_value(fixture.claim()).unwrap();
    value["later"] = json!(1);
    fixture.write_claim_file(&value.to_string());

    assert!(claim.renew(at(1), &session).unwrap());

    assert_eq!(fixture.claim().unknown.get("later"), Some(&json!(1)));
}

#[test]
fn reports_a_claim_that_cannot_be_read_or_written() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    let claims = fixture.home.project_folder("web").join("claims");
    let history = fixture.task.folder.join("history.jsonl");
    let mode = |path: &std::path::Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };

    mode(&claims, 0o500);
    assert!(matches!(
        claim.renew(at(1), &session),
        Err(Error::Io { .. })
    ));
    assert!(matches!(
        claim.release(at(1), &session),
        Err(Error::Io { .. })
    ));
    assert!(matches!(
        claim.start(at(40), &request("b")),
        Err(Error::Io { .. })
    ));
    mode(&claims, 0o700);

    mode(&history, 0o400);
    assert!(claim.start(at(80), &request("b")).is_err());
    assert!(claim.resume(at(80), "s", None).is_err());
    assert!(claim.release(at(80), &session).is_err());
    mode(&history, 0o000);
    assert!(claim.start(at(80), &request("b")).is_err());
    assert!(claim.resume(at(80), "s", None).is_err());
    assert!(claim.release(at(80), &session).is_err());
    mode(&history, 0o600);

    // An activity file that cannot be removed stops the change of the claim.
    let activity = fixture.home.activity_file("web", 1);
    fs::create_dir(&activity).unwrap();
    assert!(matches!(
        claim.release(at(80), &session),
        Err(Error::Io { .. })
    ));
    assert!(matches!(
        claim.start(at(80), &request("b")),
        Err(Error::Io { .. })
    ));
    fs::remove_dir(&activity).unwrap();

    fs::remove_dir_all(&claims).unwrap();
    fs::write(&claims, "").unwrap();
    assert!(matches!(
        claim.start(at(80), &request("b")),
        Err(Error::Io { .. })
    ));
}

#[test]
fn claims_a_new_task_before_it_is_visible_and_drops_claims_without_a_task() {
    let (folder, home) = home();
    let project = directory(folder.path(), "web");
    register(&home, "web", "WEB", &project, json!({})).unwrap();
    let claims = home.project_folder("web").join("claims");
    fs::create_dir_all(&claims).unwrap();
    let leftovers = ["7.json", "7.activity.json", "notes.txt", "x.json", "1.bak"];
    for name in leftovers {
        fs::write(claims.join(name), "{}").unwrap();
    }
    // A claim of a newer schema is never removed, nor is its activity file.
    for name in ["8.json", "8.activity.json"] {
        fs::write(claims.join(name), r#"{"schemaVersion":2}"#).unwrap();
    }
    let locks = locks(&home);
    let tasks = home.lock_tasks(&locks, &holder(), "web").unwrap();
    let new = NewTask {
        request: "a",
        working_directory: &project,
        project_root: &project,
        link: NewLink::None,
    };

    let prepared = tasks.prepare(&new).unwrap();
    let started = prepared.claim().start(at(0), &request("a")).unwrap().claim;
    assert!(home.task_folders("web").unwrap().is_empty());
    let (found, _) = prepared.publish().unwrap();

    assert_eq!(
        home.read_claim("web", 1).unwrap(),
        ClaimFile::Present(Box::new(started))
    );
    let entries = History::read(&found.folder).unwrap().entries;
    assert_eq!(entries.len(), 2);
    let mut left: Vec<_> = fs::read_dir(&claims)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(
        left,
        [
            "1.bak",
            "1.json",
            "8.activity.json",
            "8.json",
            "notes.txt",
            "x.json"
        ]
    );
}

/// The task lock is what keeps two changes of one claim apart: without it, processes read the
/// same list of runs and one change replaces the other.
#[test]
fn numbers_the_runs_of_processes_that_write_one_claim_at_once() {
    const HOME: &str = "ARGANI_CORE_TEST_CLAIM_HOME";
    const EACH: usize = 10;
    if let Some(root) = std::env::var_os(HOME) {
        let home = ArganiHome::locate(Some(&root), None).unwrap();
        let task = found(&home);
        let locks = patient_locks(&home);
        let process = std::env::var(PROCESS_INDEX).unwrap();
        wait_for_start(&home);
        for number in 0..EACH {
            let lock = task_lock(&locks);
            let mut own = step("builder");
            own.agent = format!("{process}-{number}");
            home.task_claim(&task, &lock)
                .start_run(at(0), "s", own, None, Vec::new())
                .unwrap();
        }
        return;
    }
    let fixture = fixture();
    {
        let lock = task_lock(&fixture.locks);
        let claim = fixture.home.task_claim(&fixture.task, &lock);
        claim.resume(at(0), "s", None).unwrap();
    }

    run_together(
        "numbers_the_runs_of_processes_that_write_one_claim",
        HOME,
        &fixture.home,
        8,
    );

    let mut runs: Vec<_> = fixture
        .claim()
        .running_agents
        .iter()
        .map(|agent| agent.run.run)
        .collect();
    runs.sort_unstable();
    assert_eq!(runs, (1..=80).collect::<Vec<u32>>());
    assert_eq!(fixture.claim().last_activity(), Timestamp::from(at(0)));
}

#[test]
#[should_panic(expected = "Absent")]
fn the_claim_helper_names_what_it_found_instead_of_a_claim() {
    fixture().claim();
}

#[test]
fn writes_the_unknown_fields_of_a_running_agent_back_once() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();
    let path = fixture.home.claim_file("web", 1);
    let text = fs::read_to_string(&path).unwrap();
    fixture.write_claim_file(&text.replace("\"returnCount\"", "\"future\":1,\"returnCount\""));

    assert!(claim.renew(at(1), &session).unwrap());

    let text = fs::read_to_string(&path).unwrap();
    for key in ["future", "role", "run", "startedAt", "returnCount", "write"] {
        assert_eq!(
            text.matches(&format!("\"{key}\":")).count(),
            1,
            "{key}: {text}"
        );
    }
}

#[test]
fn records_the_claim_again_when_a_stop_left_it_after_the_release() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    let left = fs::read_to_string(fixture.home.claim_file("web", 1)).unwrap();
    let release_and_leave_the_file = |minutes| {
        claim.release(at(minutes), &session).unwrap();
        fixture.write_claim_file(&left);
    };
    let acquired = (ClaimAction::Acquire, session.clone(), None);

    release_and_leave_the_file(1);
    claim.start(at(2), &request("a")).unwrap();
    assert_eq!(claim_entries(&fixture).last(), Some(&acquired));

    release_and_leave_the_file(3);
    claim.resume(at(4), &session, None).unwrap();
    claim.resume(at(5), &session, None).unwrap();
    assert_eq!(claim_entries(&fixture).last(), Some(&acquired));
    assert_eq!(claim_entries(&fixture).len(), 5);

    // Another entry after the release does not hide it, and a history that cannot take the
    // claim stops the action.
    release_and_leave_the_file(6);
    fixture
        .append_to_history(b"{\"ts\":\"2026-12-05T10:06:00.000Z\",\"kind\":\"build-started\"}\n");
    let history = fixture.task.folder.join("history.jsonl");
    fs::set_permissions(&history, fs::Permissions::from_mode(0o400)).unwrap();
    assert!(claim.start(at(7), &request("a")).is_err());
    assert!(claim.resume(at(7), &session, None).is_err());
}

#[test]
fn writes_no_release_for_an_earlier_session_when_the_claim_file_is_lost() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let earlier = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim.release(at(1), &earlier).unwrap();
    claim.start(at(2), &request("b")).unwrap();
    fs::remove_file(fixture.home.claim_file("web", 1)).unwrap();
    let history = fixture.task.folder.join("history.jsonl");
    let before = fs::read_to_string(&history).unwrap();

    claim.release(at(3), &earlier).unwrap();

    assert_eq!(fs::read_to_string(&history).unwrap(), before);
}

#[test]
fn writes_no_release_for_a_session_that_never_had_the_claim() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);

    claim.release(at(0), "never").unwrap();
    assert_eq!(fixture.events(), []);
    let session = claim.start(at(1), &request("a")).unwrap().claim.session;
    claim.release(at(2), &session).unwrap();
    claim.release(at(3), "never").unwrap();

    assert_eq!(claim_entries(&fixture).len(), 2);
}

#[test]
fn takes_no_activity_of_another_session_or_of_no_session() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let activity = |agent_session: &str| {
        let content = format!(
            "{{\"schemaVersion\":1,\"agentSession\":{agent_session},\"at\":\"2026-12-05T10:50:00.000Z\"}}"
        );
        fs::write(fixture.home.activity_file("web", 1), content).unwrap();
    };

    claim.start(at(0), &request("a")).unwrap();
    activity("\"z\"");
    assert_eq!(fixture.claim().last_activity(), at(0).into());

    let session = claim
        .start(at(40), &StartRequest::default())
        .unwrap()
        .claim
        .session;
    claim
        .start_run(at(40), &session, step("builder"), None, Vec::new())
        .unwrap();
    assert!(
        !fixture
            .home
            .record_activity("web", 1, None, at(41))
            .unwrap()
    );
    activity("null");
    assert_eq!(fixture.claim().last_activity(), at(40).into());
}

#[test]
fn stops_waiting_when_the_factory_is_started_again() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    assert!(claim.wait(at(1), &session, at(9)).unwrap());

    claim.start(at(2), &request("a")).unwrap();

    let after = fixture.claim();
    assert!(!after.waiting && after.wait_until.is_none());
}

// Edge case "forked session": the fork has a new CLI agent session.
#[test]
fn refuses_the_step_of_a_forked_session_on_a_held_and_on_a_lapsed_claim() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    let before = (fixture.claim(), fixture.entries());

    for minute in [1, 40] {
        let refused = claim.resume(at(minute), &session, Some("fork"));
        assert!(
            matches!(refused, Err(Error::TaskBusy { .. })),
            "minute {minute}: {refused:?}"
        );
    }

    assert_eq!((fixture.claim(), fixture.entries()), before);
    // The original session, and a step that does not name one, go on.
    claim.resume(at(2), &session, Some("a")).unwrap();
    claim.resume(at(2), &session, None).unwrap();
}

#[test]
fn lets_the_step_of_another_orchestrator_session_take_a_lapsed_claim() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    claim.start(at(0), &request("a")).unwrap();

    // Its CLI session differs, but it is not a fork: the orchestrator session differs too.
    let taken = claim.resume(at(40), "other", Some("b")).unwrap().claim;

    assert_eq!(
        (taken.session.as_str(), taken.agent_session),
        ("other", None)
    );
    assert_eq!(fixture.claim().session, "other");
}

#[test]
fn lets_a_step_go_on_with_a_claim_without_a_cli_session_and_writes_none() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim
        .start(at(0), &StartRequest::default())
        .unwrap()
        .claim
        .session;

    for minute in [1, 40] {
        let resumed = claim.resume(at(minute), &session, Some("b")).unwrap();
        assert_eq!(resumed.claim.agent_session, None);
    }
}

#[test]
fn never_moves_the_last_activity_back_to_an_older_activity_file() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();
    let recorded = fixture.home.record_activity("web", 1, Some("a"), at(10));
    assert!(recorded.unwrap());

    assert!(claim.renew(at(20), &session).unwrap());

    assert_eq!(fixture.claim().last_activity(), at(20).into());
    assert!(fixture.claim().is_held(at(50)));
}

// Every action of the binary is activity (FR-FAC-003).
#[test]
fn counts_a_start_that_reuses_the_claim_as_activity() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    claim.start(at(0), &request("a")).unwrap();

    claim.start(at(29), &request("a")).unwrap();

    assert_eq!(fixture.claim().last_activity(), at(29).into());
    let other = claim.start(at(31), &request("b"));
    assert!(matches!(other, Err(Error::TaskBusy { .. })), "{other:?}");
}

#[test]
fn records_the_start_over_a_lapsed_claim_as_acquire_even_with_takeover() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let first = claim.start(at(0), &request("a")).unwrap().claim.session;

    let second = claim.start(at(40), &takeover("b")).unwrap().claim.session;

    assert_eq!(
        claim_entries(&fixture).last(),
        Some(&(ClaimAction::Acquire, second, previous(&first, 0)))
    );
}

#[test]
fn records_the_abandoned_runs_before_the_takeover() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let first = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &first, step("builder"), None, Vec::new())
        .unwrap();

    claim.start(at(1), &takeover("b")).unwrap();

    assert!(matches!(
        &fixture.events()[1..],
        [
            Event::Run(record),
            Event::Claim {
                action: ClaimAction::Takeover,
                ..
            }
        ] if record.outcome == Outcome::Abandoned
    ));
}

// req: FR-BRD-013 AC 7
#[test]
fn writes_the_activity_again_after_sixty_seconds_and_not_before() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();
    let written = |after_millis| {
        let now = at(1) + std::time::Duration::from_millis(after_millis);
        fixture
            .home
            .record_activity("web", 1, Some("a"), now)
            .unwrap()
    };

    assert_eq!(
        [written(0), written(59_999), written(60_000)],
        [true, false, true]
    );
}

#[test]
fn keeps_an_unreadable_claim_when_the_history_cannot_take_the_note() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    fixture.write_claim_file("{");
    let history = fixture.task.folder.join("history.jsonl");
    fs::set_permissions(&history, fs::Permissions::from_mode(0o400)).unwrap();

    assert!(claim.release(at(1), &session).is_err());

    assert!(fixture.has_claim());
}

/// A claim, a run, its activity, and their end, each stopped after every file operation, also by a
/// power failure: the claim files stay readable, no line of the history is cut or lost, and the same
/// session can go on and end its claim.
#[test]
fn keeps_the_claim_and_the_history_whole_wherever_a_step_stops() {
    use argani_platform::test_interface::{lose_power_after, stop_after};

    let act = |fixture: &Fixture, index: usize| {
        let lock = task_lock(&fixture.locks);
        let claim = fixture.home.task_claim(&fixture.task, &lock);
        if index == 0 {
            claim.start(at(0), &request("a")).unwrap();
            return;
        }
        let session = fixture.claim().session;
        match index {
            1 => {
                let run = claim.start_run(at(1), &session, step("builder"), None, Vec::new());
                run.unwrap();
            }
            2 => {
                let written = fixture.home.record_activity("web", 1, Some("a"), at(2));
                assert!(written.unwrap());
            }
            3 => {
                claim.report_run(at(2), &session, 1, true).unwrap();
            }
            _ => claim.release(at(3), &session).unwrap(),
        }
    };
    for (index, power_fails) in (0..10).map(|case| (case / 2, case % 2 == 1)) {
        let mut stops = 0;
        for operation in 1.. {
            let fixture = fixture();
            (0..index).for_each(|before| act(&fixture, before));
            let before = fixture.events();
            let step = || {
                act(&fixture, index);
                fixture.events()
            };
            let ended = if power_fails {
                lose_power_after(fixture.home.root(), operation, step)
            } else {
                stop_after(operation, step)
            };

            let claim = fixture.home.read_claim("web", 1).unwrap();
            assert!(
                matches!(claim, ClaimFile::Present(_))
                    || (matches!(claim, ClaimFile::Absent) && [0, 4].contains(&index)),
                "{index} after {operation}"
            );
            if let Ok(activity) = fs::read(fixture.home.activity_file("web", 1)) {
                let activity = serde_json::from_slice::<serde_json::Value>(&activity);
                assert!(activity.is_ok(), "{index} after {operation}");
            }
            let history = History::read(&fixture.task.folder).unwrap();
            assert_eq!(history.skipped_lines, 0, "{index} after {operation}");
            let after = fixture.events();
            assert!(after.starts_with(&before), "{index} after {operation}");
            let lock = task_lock(&fixture.locks);
            let claim = fixture.home.task_claim(&fixture.task, &lock);
            let session = claim.start(at(4), &request("a")).unwrap().claim.session;
            claim.release(at(5), &session).unwrap();
            assert!(!fixture.has_claim(), "{index} after {operation}");
            if let Some(written) = ended {
                assert_eq!(after, written, "{index}");
                break;
            }
            stops += 1;
        }
        assert!(stops > 0, "{index}");
    }
}
