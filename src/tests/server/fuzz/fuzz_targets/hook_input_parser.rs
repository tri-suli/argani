#![no_main]

//! What Claude Code hands to a hook: the input object, the transcript it names, and the command and
//! path that the guard then judges. Nothing is run or written outside the scratch folder.

mod common;

use std::path::Path;
use std::sync::OnceLock;

use argani_core::guard::{
    Decision, Installation, Rule, ShellEvent, allows_shell, failed_shell, judge_read, judge_write,
    locate, refuse_shell,
};
use argani_core::home::ArganiHome;
use input::{Input, read_transcript, session_of};
use libfuzzer_sys::fuzz_target;

/// The binary crate has no library, so its hook input reader is compiled into this target.
#[allow(dead_code)]
#[path = "../../../../app/hook/input.rs"]
mod input;

/// What the hook input reader needs of the hook command.
pub struct Context;

impl Context {
    fn failed(&self, _project: Option<&str>, _task: Option<&str>, _message: &str) {}
}

fuzz_target!(|data: &[u8]| {
    let folder = common::scratch("hook_input_parser");
    let home = claimed_home(folder);
    let transcript = folder.join("transcript.jsonl");
    common::write(&transcript, data);
    common::repeatable(|| read_transcript(&transcript).ok());

    let Ok(raw) = std::str::from_utf8(data) else {
        return;
    };
    common::repeatable(|| session_of(raw));
    let Some(input) = Input::parse(raw) else {
        return;
    };
    common::repeatable(|| {
        let text = Input::parse(raw).map(|input| {
            format!(
                "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
                input.session(),
                input.cwd(),
                input.agent(),
                input.instance(),
                input.command(),
                input.path(),
                input.transcript(),
            )
        });
        (text, input.change().0)
    });
    judge(&input, folder, home);
});

/// A home whose task `WEB-12` has a running agent, so that a write reaches the rules about the
/// content of a file.
fn claimed_home(folder: &Path) -> &'static ArganiHome {
    static HOME: OnceLock<ArganiHome> = OnceLock::new();
    HOME.get_or_init(|| {
        let home = common::home("hook_input_parser");
        home.ensure().expect("the scratch home can be made");
        // The paths of the seeds start from this folder.
        let work = folder.join("work");
        std::fs::create_dir_all(&work).expect("the scratch folder can be written");
        let task = home.root().join("projects/web/tasks/12-contact");
        let outputs = [
            (
                "intent.md",
                include_str!("../../fixtures/intent/valid-contact-page.md"),
            ),
            (
                "spec.md",
                include_str!("../../fixtures/spec/valid-contact-page.md"),
            ),
            (
                "decision.md",
                include_str!("../../fixtures/decision/valid-approve.md"),
            ),
            (
                "review/round-1/review-code.md",
                include_str!("../../fixtures/review/valid-changes.md"),
            ),
        ]
        .map(|(name, content)| {
            let path = task.join(name);
            common::write(&path, content.as_bytes());
            path.display().to_string()
        });
        let time = "2026-01-01T00:00:00.000Z";
        let claim = serde_json::json!({"schemaVersion": 1, "session": "o", "agentSession": null,
            "claimedAt": time, "lastActivityAt": time, "hookCheckedAt": null, "waiting": false,
            "waitUntil": null, "runningAgents": [{"run": 1, "role": "builder",
                "agent": "argani:builder", "stage": "needs-build", "revision": 1, "model": null,
                "startedAt": time, "returnCount": 0, "write": outputs}]});
        common::write(&home.claim_file("web", 12), claim.to_string().as_bytes());
        // Only the rule about the content of a review refuses this seed, so the claim is in force.
        let seed = include_str!("../../fixtures/hook-input/valid-review-edit.json");
        let input = Input::parse(seed).expect("the seed is a hook input");
        let target = locate(&home, &work, input.path().expect("the seed names a file"));
        let decision = judge_write(&home, &target, &input.actor(), input.change().1);
        assert!(
            matches!(&decision, Decision::Deny(denial) if denial.rule == Rule::VerdictLine),
            "{decision:?}"
        );
        home
    })
}

fn judge(input: &Input, folder: &Path, home: &ArganiHome) {
    let cwd = folder.join("work");
    let launcher = folder.join("package/native/argani");
    let actor = input.actor();
    if let Some(command) = input.command() {
        let installation = Installation {
            home: Some(home),
            user_home: Some(folder),
            launcher: Some(&launcher),
        };
        let event = ShellEvent {
            command,
            cwd: &cwd,
            actor,
        };
        common::repeatable(|| {
            (
                refuse_shell(&installation, &event, &|| Ok(true)),
                allows_shell(&installation, &event),
                failed_shell(&installation, &event),
            )
        });
    }
    if let Some(path) = input.path() {
        common::repeatable(|| {
            let target = locate(home, &cwd, path);
            (
                judge_write(home, &target, &actor, input.change().1),
                judge_read(home, &cwd, path),
            )
        });
    }
}
