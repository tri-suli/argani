//! A home with one task, `WEB-12`, and its claim.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use super::*;
use crate::home::ArganiHome;
use crate::home::testing::home;

pub const REVIEW_CODE: &str = "review/round-1/review-code.md";

pub struct Fixture {
    pub folder: tempfile::TempDir,
    pub home: ArganiHome,
    pub task: PathBuf,
    pub project: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        let (folder, home) = home();
        home.ensure().unwrap();
        let task = home.root().join("projects/web/tasks/12-contact");
        fs::create_dir_all(task.join("notes")).unwrap();
        let project = home.root().parent().unwrap().join("web");
        fs::create_dir_all(&project).unwrap();
        Self {
            folder,
            home,
            task,
            project,
        }
    }

    /// The absolute path of a file of the task.
    pub fn path(&self, relative: &str) -> String {
        self.task.join(relative).display().to_string()
    }

    /// Writes the claim of the task with one running run per agent and its outputs.
    pub fn claim(&self, agent_session: Option<&str>, runs: &[(&str, &[&str])]) {
        let time = "2026-01-01T00:00:00.000Z";
        let runs: Vec<Value> = runs
            .iter()
            .enumerate()
            .map(|(index, (agent, outputs))| {
                let write: Vec<String> = outputs.iter().map(|path| self.path(path)).collect();
                json!({"run": index + 1, "role": "builder", "agent": agent, "stage": "build",
                    "revision": 1, "model": null, "startedAt": time, "returnCount": 0,
                    "write": write})
            })
            .collect();
        let claim = json!({"schemaVersion": 1, "session": "o", "agentSession": agent_session,
            "claimedAt": time, "lastActivityAt": time, "hookCheckedAt": null,
            "waiting": false, "waitUntil": null, "runningAgents": runs});
        let path = self.home.claim_file("web", 12);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, claim.to_string()).unwrap();
    }

    pub fn actor<'a>(&self, caller: Caller<'a>) -> Actor<'a> {
        Actor {
            session: Some("s1"),
            caller,
        }
    }

    pub fn judge(&self, caller: Caller<'_>, path: &str, change: Change<'_>) -> Decision {
        let path = self.task.join(path);
        let target = locate(&self.home, &self.project, path.to_str().unwrap());
        judge_write(&self.home, &target, &self.actor(caller), change)
    }

    pub fn name(&self, decision: Decision) -> &'static str {
        match decision {
            Decision::Deny(denial) => denial.rule.name(),
            Decision::Allow => "allow",
            Decision::None => "none",
        }
    }

    pub fn text(&self, caller: Caller<'_>, path: &str, content: &str) -> &'static str {
        self.name(self.judge(caller, path, Change::Write(Some(content))))
    }

    /// Like [`Self::text`] for a path from the project folder; `None` is no opinion.
    pub fn write(&self, caller: Caller<'_>, path: impl AsRef<Path>) -> Option<&'static str> {
        let path = path.as_ref().to_str().unwrap();
        let target = locate(&self.home, &self.project, path);
        let actor = self.actor(caller);
        let decision = judge_write(&self.home, &target, &actor, Change::Write(Some("x")));
        Some(self.name(decision)).filter(|name| *name != "none")
    }

    pub fn main(&self, path: impl AsRef<Path>) -> Option<&'static str> {
        self.write(Caller::Main, path)
    }
}
