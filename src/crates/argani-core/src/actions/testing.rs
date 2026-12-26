//! Helpers of the unit tests of this module: a home with task `WEB-1` in its folder.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argani_platform::lock::{ActionLocks, Holder};
use serde_json::json;

use super::{Actions, Error, Refusal};
use crate::checker::Environment;
use crate::home::testing::{directory, holder, home, locks, register, tree};
use crate::home::{ArganiHome, FoundTask, History, NewLink, NewTask, TaskCode, TaskSnapshot};
use crate::stage::tests::Folder;
use crate::stage::{self, Stage};

pub(super) struct Fixture {
    _folder: tempfile::TempDir,
    pub home: ArganiHome,
    pub task: FoundTask,
    locks: ActionLocks,
    holder: Holder,
}

/// 2026-12-05T10:00:00Z.
pub(super) fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_796_464_800)
}

/// A `PATH` that has only `npm`.
pub(super) fn environment() -> Environment<'static> {
    Environment {
        program_exists: &|program| program == "npm",
        screenshot_tool: true,
        recorded_criteria: &[],
        working_file: &|_| None,
    }
}

pub(super) fn found(home: &ArganiHome) -> FoundTask {
    FoundTask {
        project: "web".to_owned(),
        code: TaskCode::parse("WEB-1").unwrap(),
        slug: "a".to_owned(),
        folder: home.tasks_folder("web").join("01-a"),
        title: "Add a contact page".to_owned(),
    }
}

pub(super) fn fixture(files: Folder) -> Fixture {
    fixture_with(files, json!({}))
}

/// `fixture` with more settings for its project.
pub(super) fn fixture_with(files: Folder, settings: serde_json::Value) -> Fixture {
    let (folder, home) = home();
    let root = directory(folder.path(), "web");
    register(&home, "web", "WEB", &root, settings).unwrap();
    let task = found(&home);
    for (name, content) in &files.0.files {
        write(&task.folder.join(name), content.as_deref().unwrap());
    }
    let locks = locks(&home);
    Fixture {
        _folder: folder,
        home,
        task,
        locks,
        holder: holder(),
    }
}

pub(super) fn write(path: &Path, content: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

impl Fixture {
    /// A further task of the project, created the way every task is.
    pub fn another(&self, request: &str) -> FoundTask {
        let root = self.home.project("web").unwrap().paths[0].clone();
        let tasks = self
            .home
            .lock_tasks(&self.locks, &self.holder, "web")
            .unwrap();
        let new = NewTask {
            request,
            working_directory: &root,
            project_root: &root,
            link: NewLink::None,
        };
        tasks.prepare(&new).unwrap().publish().unwrap().0
    }

    pub fn actions(&self) -> Actions<'_> {
        Actions {
            home: &self.home,
            locks: &self.locks,
            holder: &self.holder,
            clock: &now,
            pending: Default::default(),
        }
    }

    pub fn stage(&self) -> Stage {
        let snapshot = TaskSnapshot::read(&self.task.folder).unwrap();
        let project = self.home.project("web").unwrap();
        stage::derive(Some(&snapshot), Some(&project))
    }

    pub fn has(&self, name: &str) -> bool {
        self.task.folder.join(name).exists()
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.task.folder.join(name)).unwrap()
    }

    pub fn put(&self, name: &str, content: &str) {
        write(&self.task.folder.join(name), content.as_bytes());
    }

    pub fn tree(&self) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        tree(&self.task.folder)
    }

    /// The files of the task without the history that every action adds to.
    pub fn artifacts(&self) -> std::collections::BTreeMap<std::path::PathBuf, Vec<u8>> {
        let mut found = self.tree();
        found.remove(&self.task.folder.join("history.jsonl"));
        found
    }

    /// A claim of the task that `session` holds at `now`.
    pub fn claim(&self, session: &str) {
        let at = "2026-12-05T10:00:00.000Z";
        let claim = json!({
            "schemaVersion": 1, "session": session, "agentSession": null, "claimedAt": at,
            "lastActivityAt": at, "hookCheckedAt": at, "waiting": false, "waitUntil": null,
            "runningAgents": [],
        });
        write(
            &self.home.claim_file("web", 1),
            claim.to_string().as_bytes(),
        );
    }

    pub fn history(&self) -> History {
        History::read(&self.task.folder).unwrap()
    }
}

pub(super) fn refusal<T: std::fmt::Debug>(result: super::Result<T>) -> Refusal {
    match result {
        Err(Error::Refused(refusal)) => refusal,
        other => panic!("{other:?}"),
    }
}

// Starting a program is for files named `tests.rs` only (FR-ARC-013).
mod tests;
pub(super) use tests::{finishes_in_child, in_child};
