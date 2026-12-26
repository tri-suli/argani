use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::{Duration, UNIX_EPOCH};

use argani_platform::lock::{ActionLocks, Lock, LockGuard};
use serde_json::{Value, json};

use super::*;
use crate::home::testing::holder;
use crate::home::{DetectedBy, Error, Link, LinkKind, SplitAfter, SplitPart, SplitReason};

fn task_lock(locks: &ActionLocks) -> LockGuard<'_> {
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 1,
    };
    locks.acquire(&lock, &holder()).unwrap()
}

fn at(seconds: u64) -> std::time::SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

fn text(folder: &Path) -> String {
    fs::read_to_string(folder.join(HISTORY_FILE)).unwrap()
}

/// One line of every kind of PRD-05 10.5, as the files hold it.
fn every_kind() -> Vec<Value> {
    let run = json!({
        "kind": "run", "run": 1, "role": "intake", "scope": null, "criteria": null,
        "agent": "argani:intake", "mode": null, "paths": null, "model": "opus",
        "stage": "needs-intake", "round": null, "revision": 0, "session": "s",
        "startedAt": "2026-12-04T09:00:00.200Z", "endedAt": "2026-12-04T09:04:11.900Z",
        "durationMs": 251700,
        "tokens": {"input": 1, "output": 2, "cacheCreation": 0, "cacheRead": 3, "total": 6},
        "outcome": "ended", "invocationFailed": false,
    });
    let mut lines = vec![
        json!({"kind": "stage", "stage": "needs-intake", "column": "Intake", "reason": null}),
        json!({"kind": "stage", "stage": "needs-human", "column": "Needs human", "reason": "question"}),
        json!({"kind": "claim", "action": "acquire", "session": "s"}),
        json!({"kind": "claim", "action": "takeover", "session": "t", "previousSession": "s",
               "previousLastActivityAt": "2026-12-04T09:00:00.000Z"}),
        run,
        json!({"kind": "run-result", "run": 1, "result": "failed", "violations": ["ac-numbering-invalid"]}),
        json!({"kind": "build-started"}),
        json!({"kind": "time-limit-exceeded", "limitMinutes": 60, "usedMinutes": 65}),
        json!({"kind": "time-limit-changed", "fromMinutes": 30, "toMinutes": 45}),
        json!({"kind": "split", "revision": 0, "parts": [
            {"index": 2, "description": "api", "reason": "ac-limit", "after": ["origin", 3]}]}),
        json!({"kind": "split", "revision": 1, "parts": [], "cannotSplit": "one table", "criteriaCount": 9}),
        json!({"kind": "link", "action": "set", "by": "intake",
               "continues": {"code": "WEB-2", "kind": "fix", "detectedBy": "intake", "reason": "why"}}),
        json!({"kind": "link", "action": "removed", "continues": null, "by": "human"}),
        json!({"kind": "empty-change", "round": 1, "revision": 0}),
        json!({"kind": "notice", "key": "human-action-notice", "criteria": ["AC-1"]}),
        json!({"kind": "notice", "key": "snapshot-recreated"}),
    ];
    for line in &mut lines {
        line["ts"] = json!("2026-12-04T09:00:00.100Z");
    }
    lines
}

#[test]
fn writes_every_kind_of_entry_in_the_form_it_reads() {
    let folder = tempfile::tempdir().unwrap();
    let locks = ActionLocks::new(folder.path());
    let lock = task_lock(&locks);
    let wanted = every_kind();
    let source: String = wanted.iter().map(|line| format!("{line}\n")).collect();
    let read = tempfile::tempdir().unwrap();
    fs::write(read.path().join(HISTORY_FILE), source).unwrap();

    let history = History::read(read.path()).unwrap();
    assert_eq!(history.skipped_lines, 0);
    for entry in &history.entries {
        History::append(folder.path(), &lock, entry.ts.time(), entry.event.clone()).unwrap();
    }

    let written: Vec<Value> = text(folder.path())
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(written, wanted);
    assert!(matches!(
        &history.entries[9].event,
        Event::Split { parts, .. } if *parts == [SplitPart {
            index: 2,
            description: "api".to_owned(),
            reason: SplitReason::AcLimit,
            after: vec![SplitAfter::Origin, SplitAfter::Part(3)],
        }]
    ));
    assert!(matches!(
        &history.entries[11].event,
        Event::Link {
            continues: Some(Link {
                kind: LinkKind::Fix,
                ..
            }),
            by: DetectedBy::Intake,
            ..
        }
    ));
}

#[test]
fn skips_and_counts_damaged_lines_and_takes_newer_fields() {
    let folder = tempfile::tempdir().unwrap();
    let good = r#"{"ts":"2026-12-04T09:00:00.000Z","kind":"build-started","added":{"later":1}}"#;
    let damaged = [
        "{\"cut",
        "[1]",
        r#"{"ts":"2026-12-04T09:00:00.000Z","kind":"from-the-future"}"#,
        r#"{"ts":"yesterday","kind":"build-started"}"#,
        r#"{"kind":"build-started"}"#,
        r#"{"ts":"2026-12-04T09:00:00.000Z","kind":"claim","action":"lend","session":"s"}"#,
        r#"{"ts":"2026-12-04T09:00:00.000Z","kind":"split","revision":0,"parts":[{"index":2,"description":"a","reason":"ac-limit","after":["start"]}]}"#,
    ];
    let mut content = format!("{good}\n\n{}\n", damaged.join("\n")).into_bytes();
    content.extend(b"\xff\xfe\n");
    content.extend(format!("{good}\n{{\"ts\":\"2026").bytes());
    fs::write(folder.path().join(HISTORY_FILE), content).unwrap();

    let history = History::read(folder.path()).unwrap();

    assert_eq!(history.entries.len(), 2);
    assert_eq!(history.skipped_lines, damaged.len() + 2);
}

#[test]
fn reads_a_missing_history_as_empty_and_reports_one_that_cannot_be_read() {
    let folder = tempfile::tempdir().unwrap();
    assert_eq!(History::read(folder.path()).unwrap(), History::default());

    let file = folder.path().join(HISTORY_FILE);
    fs::write(&file, "").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    assert!(matches!(
        History::read(folder.path()),
        Err(Error::Io { .. })
    ));

    fs::remove_file(&file).unwrap();
    fs::create_dir(&file).unwrap();
    assert!(matches!(
        History::read(folder.path()),
        Err(Error::Io { .. })
    ));
}

// req: FR-ARC-007 AC 5
#[test]
fn appends_after_a_cut_off_line() {
    let folder = tempfile::tempdir().unwrap();
    let locks = ActionLocks::new(folder.path());
    let lock = task_lock(&locks);
    History::append(folder.path(), &lock, at(1), Event::BuildStarted).unwrap();
    OpenOptions::new()
        .append(true)
        .open(folder.path().join(HISTORY_FILE))
        .unwrap()
        .write_all(b"{\"ts\":\"2026")
        .unwrap();

    History::append(folder.path(), &lock, at(2), Event::BuildStarted).unwrap();

    let history = History::read(folder.path()).unwrap();
    let times: Vec<_> = history
        .entries
        .iter()
        .map(|entry| entry.ts.time())
        .collect();
    assert_eq!(times, [at(1), at(2)]);
    assert_eq!(history.skipped_lines, 1);
}

#[test]
fn records_a_stage_only_when_it_differs_from_the_last_one() {
    let folder = tempfile::tempdir().unwrap();
    let locks = ActionLocks::new(folder.path());
    let lock = task_lock(&locks);
    let record = |seconds, stage: &str, column, reason: Option<&str>| {
        History::record_stage(folder.path(), &lock, at(seconds), stage, column, reason).unwrap()
    };

    assert!(record(1, "needs-spec", Column::Spec, None));
    History::append(folder.path(), &lock, at(2), Event::BuildStarted).unwrap();
    assert!(!record(3, "needs-spec", Column::Spec, None));
    assert!(record(
        4,
        "needs-human",
        Column::NeedsHuman,
        Some("question")
    ));
    assert!(record(
        5,
        "needs-human",
        Column::NeedsHuman,
        Some("approval")
    ));
    assert!(record(6, "needs-human", Column::Spec, Some("approval")));
    assert!(record(7, "needs-spec", Column::Spec, Some("approval")));

    assert_eq!(History::read(folder.path()).unwrap().entries.len(), 6);
}

#[test]
fn reports_a_history_that_cannot_be_written() {
    let folder = tempfile::tempdir().unwrap();
    let locks = ActionLocks::new(folder.path());
    let lock = task_lock(&locks);
    fs::create_dir(folder.path().join(HISTORY_FILE)).unwrap();

    let appended = History::append(folder.path(), &lock, at(1), Event::BuildStarted);
    let recorded = History::record_stage(folder.path(), &lock, at(1), "done", Column::Done, None);

    assert!(matches!(appended, Err(Error::Io { .. })));
    assert!(matches!(recorded, Err(Error::Io { .. })));

    let history = folder.path().join(HISTORY_FILE);
    fs::remove_dir(&history).unwrap();
    fs::write(&history, "").unwrap();
    fs::set_permissions(&history, fs::Permissions::from_mode(0o400)).unwrap();
    let recorded = History::record_stage(folder.path(), &lock, at(1), "done", Column::Done, None);
    assert!(matches!(recorded, Err(Error::Io { .. })));
}
