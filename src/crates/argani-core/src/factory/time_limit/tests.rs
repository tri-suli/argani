use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::Duration;

use serde_json::json;

use super::*;
use crate::factory::testing::{at, fixture, request, step, task_lock};
use crate::home::testing::{directory, home, register};
use crate::home::{ClaimAction, Column, PreviousClaim, Risk};
use crate::home::{Entry, Event};

fn entry(minutes: u64, event: Event) -> Entry {
    Entry {
        ts: at(minutes).into(),
        event,
    }
}

fn started(minutes: u64) -> Entry {
    entry(minutes, Event::BuildStarted)
}

fn stage(minutes: u64, column: Column) -> Entry {
    let event = Event::Stage {
        stage: "x".to_owned(),
        column,
        reason: None,
    };
    entry(minutes, event)
}

fn claimed(minutes: u64, action: ClaimAction, previous_activity: Option<u64>) -> Entry {
    let previous = previous_activity.map(|activity| PreviousClaim {
        previous_session: "old".to_owned(),
        previous_last_activity_at: at(activity).into(),
    });
    let event = Event::Claim {
        action,
        session: "s".to_owned(),
        previous,
    };
    entry(minutes, event)
}

fn minutes(used: Duration) -> u64 {
    used.as_secs() / 60
}

fn used(entries: &[Entry], last_activity: Option<u64>, now: u64) -> u64 {
    let activity = last_activity.map(|minutes| at(minutes).into());
    minutes(time_used(entries, activity, at(now)))
}

// req: FR-BRD-015 AC 1
#[test]
fn counts_neither_needs_human_nor_the_time_without_a_claim() {
    let entries = [
        started(0),
        stage(0, Column::Build),
        stage(20, Column::NeedsHuman),
        stage(50, Column::Build),
        claimed(50, ClaimAction::Release, None),
        claimed(65, ClaimAction::Acquire, None),
    ];

    let worked = time_used(&entries, Some(at(105).into()), at(110));

    assert_eq!(worked, Duration::from_secs(65 * 60));
    let (folder, home) = home();
    let path = directory(folder.path(), "web");
    register(&home, "web", "WEB", &path, json!({})).unwrap();
    let project = home.project("web").unwrap();
    let limit = limit_minutes(None, &project, Some(Risk::Medium));
    assert_eq!(limit, Some(60));
    assert!(is_exceeded(&entries, worked, 60));
}

// req: FR-BRD-015 AC 3
#[test]
fn never_goes_down_and_stops_counting_thirty_minutes_after_the_last_activity() {
    let entries = [started(0), claimed(0, ClaimAction::Acquire, None)];

    let found: Vec<_> = [20, 40, 60].map(|now| used(&entries, Some(0), now)).into();

    assert_eq!(found, [20, 30, 30]);
}

#[test]
fn takes_the_last_entry_for_the_last_activity_of_a_claim_that_is_lost() {
    let mut entries = vec![
        claimed(0, ClaimAction::Acquire, None),
        started(0),
        stage(10, Column::Build),
    ];
    let lost: Vec<_> = [20, 40, 600].map(|now| used(&entries, None, now)).into();
    assert_eq!(lost, [20, 40, 40]);

    // The next session cannot name the claim that it did not find.
    entries.push(claimed(600, ClaimAction::Acquire, None));
    assert_eq!(used(&entries, Some(605), 610), 50);

    entries.push(claimed(610, ClaimAction::Release, None));
    assert_eq!(used(&entries, None, 900), 50);
}

// req: FR-BRD-013 AC 9
#[test]
fn never_revives_a_lapsed_claim_from_a_hook() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    claim
        .start_run(at(0), &session, step("builder"), None, Vec::new())
        .unwrap();
    let used = |now| {
        time_used(
            &fixture.entries(),
            Some(fixture.claim().last_activity()),
            now,
        )
    };
    fixture
        .append_to_history(b"{\"ts\":\"2026-12-05T10:00:00.000Z\",\"kind\":\"build-started\"}\n");
    let before = used(at(40));

    let written = fixture.home.record_activity("web", 1, Some("a"), at(40));

    assert!(!written.unwrap());
    assert!(!fixture.home.activity_file("web", 1).exists());
    assert!(!fixture.claim().is_held(at(40)));
    assert_eq!(used(at(40)), before);
}

// req: FR-BRD-013 AC 18
#[test]
fn counts_the_time_without_a_claim_from_the_lapse_not_from_the_late_release() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let claim = fixture.home.task_claim(&fixture.task, &lock);
    let session = claim.start(at(0), &request("a")).unwrap().claim.session;
    fixture
        .append_to_history(b"{\"ts\":\"2026-12-05T10:00:00.000Z\",\"kind\":\"build-started\"}\n");

    claim.release(at(50), &session).unwrap();

    assert_eq!(
        fixture.events()[2],
        Event::Claim {
            action: ClaimAction::Release,
            session: session.clone(),
            previous: Some(PreviousClaim {
                previous_session: session,
                previous_last_activity_at: at(0).into(),
            }),
        }
    );
    let used = time_used(&fixture.entries(), None, at(90));
    assert_eq!(used, Duration::from_secs(30 * 60));
}

#[test]
fn counts_nothing_before_the_build_and_nothing_after_done() {
    assert_eq!(used(&[stage(0, Column::Done)], None, 90), 0);
    let entries = [
        stage(0, Column::Done),
        stage(5, Column::NeedsHuman),
        started(10),
        stage(15, Column::Build),
        stage(40, Column::Done),
        stage(50, Column::NeedsHuman),
        claimed(60, ClaimAction::Release, None),
    ];

    // Needs human from minute 10 to 15 is not counted.
    assert_eq!(used(&entries, None, 90), 25);
}

#[test]
fn counts_overlapping_pauses_once_and_an_open_one_until_now() {
    let entries = [
        started(0),
        stage(10, Column::NeedsHuman),
        claimed(12, ClaimAction::Release, None),
        stage(14, Column::NeedsHuman),
        claimed(20, ClaimAction::Release, None),
        claimed(30, ClaimAction::Acquire, None),
        stage(25, Column::Build),
    ];
    assert_eq!(used(&entries, Some(30), 40), 20);
    let open = [started(0), stage(10, Column::NeedsHuman)];
    assert_eq!(used(&open, None, 40), 10);
    let released = [started(0), claimed(10, ClaimAction::Release, None)];
    assert_eq!(used(&released, None, 400), 10);
}

#[test]
fn takes_a_late_release_of_a_held_claim_for_no_lost_claim() {
    let held = [
        started(0),
        claimed(0, ClaimAction::Acquire, None),
        claimed(90, ClaimAction::Release, None),
    ];

    assert_eq!(used(&held, None, 400), 90);
}

#[test]
fn starts_a_gap_at_the_lapse_and_none_for_a_takeover_of_a_held_claim() {
    let taken = [started(0), claimed(20, ClaimAction::Takeover, Some(10))];
    assert_eq!(used(&taken, Some(20), 30), 30);
    let lapsed = [started(0), claimed(100, ClaimAction::Acquire, Some(10))];
    assert_eq!(used(&lapsed, Some(100), 110), 50);
    let released = [
        started(0),
        claimed(100, ClaimAction::Release, Some(10)),
        claimed(120, ClaimAction::Acquire, None),
    ];
    assert_eq!(used(&released, Some(120), 130), 50);
    // A clock that went back adds nothing.
    let back = [started(50), claimed(20, ClaimAction::Release, None)];
    assert_eq!(used(&back, None, 40), 0);
}

#[test]
fn takes_the_last_change_of_the_limit_and_else_the_one_of_the_risk() {
    let (folder, home) = home();
    let path = directory(folder.path(), "web");
    let limits = json!({"timeLimits": {"low": "10m", "high": "3h"}});
    register(&home, "web", "WEB", &path, limits).unwrap();
    let project = home.project("web").unwrap();
    let limit = |file, risk| limit_minutes(file, &project, risk);

    assert_eq!(limit(None, Some(Risk::Low)), Some(10));
    assert_eq!(limit(None, Some(Risk::Medium)), Some(60));
    assert_eq!(limit(None, Some(Risk::High)), Some(180));
    assert_eq!(limit(None, None), None);
    let changes = "# Time limit: x\n\n## 2026-12-03T10:30:00Z\nFrom: 30m\nTo: 45m\nReason: a\n\n\
                   ## 2026-12-03T11:30:00Z\nFrom: 45m\nTo: 2h\nReason: b\nTo: 9h\n";
    assert_eq!(limit(Some(changes), Some(Risk::Low)), Some(120));
    let broken = "## 2026-12-03T10:30:00Z\nTo: 45m\n\n## later\nTo: soon\n\n## last\nTo: 1.5h\n";
    assert_eq!(limit(Some(broken), None), Some(45));
    assert_eq!(limit(Some("# Time limit: x\n"), Some(Risk::Low)), Some(10));
}

#[test]
fn marks_each_limit_once_when_the_used_time_passes_it() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let folder = &fixture.task.folder;
    let record = |used: u64, limit| {
        let used = Duration::from_secs(used);
        record_exceeded(folder, &lock, at(0), used, limit).unwrap()
    };

    assert!(!record(30 * 60, 30));
    assert!(record(30 * 60 + 61, 30));
    assert!(!record(40 * 60, 30));
    assert!(record(50 * 60, 45));

    assert_eq!(
        fixture.events(),
        [(30, 31), (45, 50)].map(|(limit_minutes, used_minutes)| Event::TimeLimitExceeded {
            limit_minutes,
            used_minutes,
        })
    );
    // The mark stays although the used time of a partly damaged history is lower.
    assert!(is_exceeded(&fixture.entries(), Duration::ZERO, 45));
    assert!(!is_exceeded(&fixture.entries(), Duration::ZERO, 60));
}

#[test]
fn reports_a_history_that_cannot_take_the_mark() {
    let fixture = fixture();
    let lock = task_lock(&fixture.locks);
    let history = fixture.task.folder.join("history.jsonl");
    fixture.append_to_history(b"{\"cut\n");
    let record = |folder: &Path| record_exceeded(folder, &lock, at(0), Duration::from_secs(120), 1);
    for mode in [0o400, 0o000] {
        fs::set_permissions(&history, fs::Permissions::from_mode(mode)).unwrap();
        assert!(record(&fixture.task.folder).is_err());
    }
    fs::set_permissions(&history, fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn counts_no_time_twice_when_the_clock_went_back_inside_a_pause() {
    let entries = [
        started(0),
        stage(20, Column::NeedsHuman),
        stage(10, Column::Build),
    ];

    assert_eq!(used(&entries, None, 30), 30);
}
