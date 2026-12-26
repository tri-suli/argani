//! Helpers of the unit tests of this module. Times are minutes after a fixed
//! start, never the wall clock.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argani_platform::lock::{ActionLocks, Lock, LockGuard};
use serde_json::{Value, json};

use super::*;
use crate::events::{Envelope, Source};
use crate::home::testing::{holder, home, locks};
use crate::home::{ArganiHome, Entry, Event, FoundTask, History, Step, TaskCode};

pub(super) struct Fixture {
    _folder: tempfile::TempDir,
    pub home: ArganiHome,
    pub task: FoundTask,
    pub locks: ActionLocks,
}

/// A home with task `WEB-1`, whose history is empty.
pub(super) fn fixture() -> Fixture {
    let (folder, home) = home();
    home.ensure().unwrap();
    let task = found(&home);
    fs::create_dir_all(&task.folder).unwrap();
    let locks = locks(&home);
    Fixture {
        _folder: folder,
        home,
        task,
        locks,
    }
}

pub(super) fn found(home: &ArganiHome) -> FoundTask {
    FoundTask {
        project: "web".to_owned(),
        code: TaskCode::parse("WEB-1").unwrap(),
        slug: "a".to_owned(),
        folder: home.tasks_folder("web").join("01-a"),
        title: String::new(),
    }
}

pub(super) fn task_lock(locks: &ActionLocks) -> LockGuard<'_> {
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 1,
    };
    locks.acquire(&lock, &holder()).unwrap()
}

/// 2026-12-05T10:00:00Z plus `minutes`.
pub(super) fn at(minutes: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_796_464_800 + minutes * 60)
}

pub(super) fn request(agent_session: &str) -> StartRequest {
    StartRequest {
        agent_session: Some(agent_session.to_owned()),
        ..StartRequest::default()
    }
}

pub(super) fn step(role: &str) -> Step {
    Step {
        role: role.to_owned(),
        agent: format!("argani:{role}"),
        stage: "needs-build".to_owned(),
        round: Some(1),
        ..Step::default()
    }
}

impl Fixture {
    pub fn events(&self) -> Vec<Event> {
        let entries = History::read(&self.task.folder).unwrap().entries;
        entries.into_iter().map(|entry| entry.event).collect()
    }

    pub fn entries(&self) -> Vec<Entry> {
        History::read(&self.task.folder).unwrap().entries
    }

    pub fn claim(&self) -> Claim {
        match self.home.read_claim("web", 1).unwrap() {
            ClaimFile::Present(claim) => *claim,
            other => panic!("{other:?}"),
        }
    }

    pub fn has_claim(&self) -> bool {
        self.home.claim_file("web", 1).exists()
    }

    /// One `agent-stop` line of the hook.
    pub fn agent_stop(&self, minutes: u64, run: u32, tokens: Value) {
        let envelope = Envelope {
            event: "agent-stop",
            source: Source::Hook,
            session: Some("cli"),
            project: Some("web"),
            task: Some("WEB-1"),
        };
        let fields = json!({"run": run, "tokens": tokens});
        let fields = fields.as_object().cloned().unwrap();
        assert!(
            self.home
                .write_event(at(minutes), &envelope, fields)
                .unwrap()
        );
    }

    pub fn write_claim_file(&self, content: &str) {
        let path = self.home.claim_file("web", 1);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    pub fn append_to_history(&self, bytes: &[u8]) {
        OpenOptions::new()
            .append(true)
            .create(true)
            .open(self.task.folder.join("history.jsonl"))
            .unwrap()
            .write_all(bytes)
            .unwrap();
    }
}
