//! Helpers that run a test in a child process which the crash interface stops.

use super::{Actions, Fixture, found, now};
use crate::home::testing::{holder, locks};
use crate::home::{ArganiHome, FoundTask};

/// Where a child test finds the home of its parent.
const CRASH_HOME: &str = "ARGANI_CORE_TEST_ACTIONS_HOME";

/// Runs `test` of this binary and stops it after file operation `operation`; true when the test
/// ended before that.
pub(in crate::actions) fn finishes_in_child(fixture: &Fixture, test: &str, operation: u32) -> bool {
    std::process::Command::new(std::env::current_exe().unwrap())
        .args([test, "--exact"])
        .env(CRASH_HOME, fixture.home.root())
        .env(
            "ARGANI_TEST_CRASH_AFTER_FILE_OPERATION",
            operation.to_string(),
        )
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// In a child test: runs `action` on the task of the parent; does nothing in an ordinary run.
pub(in crate::actions) fn in_child(action: impl FnOnce(&Actions<'_>, &FoundTask)) {
    let Some(root) = std::env::var_os(CRASH_HOME) else {
        return;
    };
    let home = ArganiHome::locate(Some(&root), None).unwrap();
    let locks = locks(&home);
    let actions = Actions {
        home: &home,
        locks: &locks,
        holder: &holder(),
        clock: &now,
        pending: Default::default(),
    };
    action(&actions, &found(&home));
}
