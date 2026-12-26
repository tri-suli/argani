#![no_main]

//! What Claude Code hands to a hook: the input object, the transcript it names, and the command and
//! path that the guard then judges. Nothing is run or written outside the scratch folder.

mod common;

use std::path::Path;

use argani_core::guard::{
    Installation, ShellEvent, allows_shell, failed_shell, judge_read, judge_write, locate,
    refuse_shell,
};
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
    let home = common::home("hook_input_parser");
    home.ensure().expect("the scratch home can be made");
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
    judge(&input, folder, &home);
});

fn judge(input: &Input, folder: &Path, home: &argani_core::home::ArganiHome) {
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
