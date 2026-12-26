//! Test interface of debug builds. A release build does not contain this module.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

use crate::Operation;

/// `n`: the process aborts right after its n-th file operation.
const CRASH_AFTER_FILE_OPERATION: &str = "ARGANI_TEST_CRASH_AFTER_FILE_OPERATION";
/// Path of a file holding the current time, for example `2026-12-12T09:30:00.000Z`.
const CLOCK_FILE: &str = "ARGANI_TEST_CLOCK_FILE";

#[derive(Debug, PartialEq, Eq)]
pub struct Step {
    pub operation: Operation,
    pub path: PathBuf,
}

thread_local! {
    static RECORDING: RefCell<Option<Vec<Step>>> = const { RefCell::new(None) };
}

/// Runs `action` and returns the file operations it made on this thread, in order.
pub fn record<T>(action: impl FnOnce() -> T) -> (T, Vec<Step>) {
    RECORDING.set(Some(Vec::new()));
    let result = action();
    (result, RECORDING.take().unwrap_or_default())
}

pub(crate) fn completed(operation: Operation, path: &Path) {
    static CRASH_AFTER: LazyLock<Option<u64>> =
        LazyLock::new(|| std::env::var(CRASH_AFTER_FILE_OPERATION).ok()?.parse().ok());
    static COUNT: AtomicU64 = AtomicU64::new(0);

    RECORDING.with_borrow_mut(|recording| {
        if let Some(steps) = recording {
            steps.push(Step {
                operation,
                path: path.to_owned(),
            });
        }
    });
    if CRASH_AFTER.is_some_and(|last| COUNT.fetch_add(1, Ordering::SeqCst) + 1 == last) {
        std::process::abort();
    }
}

pub(crate) fn clock_now() -> Option<SystemTime> {
    let file = std::env::var_os(CLOCK_FILE)?;
    let time = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| crate::clock::parse_rfc3339(text.trim()));
    // A test that falls back to the real clock would pass or fail at random.
    Some(time.unwrap_or_else(|| stop(&file)))
}

/// Moves the fake clock forward; `false` when there is no fake clock.
pub(crate) fn clock_advance(duration: Duration) -> bool {
    let Some(now) = clock_now() else {
        return false;
    };
    if let Some(file) = std::env::var_os(CLOCK_FILE)
        && replace(Path::new(&file), &crate::clock::rfc3339(now + duration)).is_err()
    {
        stop(&file);
    }
    true
}

/// Renames a complete file over the clock file, so that no reader sees it half written.
/// Not one of the counted file operations.
fn replace(file: &Path, text: &str) -> std::io::Result<()> {
    static COUNT: AtomicU64 = AtomicU64::new(0);
    let mut next = file.as_os_str().to_owned();
    next.push(format!(
        ".{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::write(&next, text)?;
    std::fs::rename(&next, file)
}

fn stop(file: &std::ffi::OsStr) -> ! {
    eprintln!("cannot use the clock file {}", file.display());
    std::process::abort()
}
