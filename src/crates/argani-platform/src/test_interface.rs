//! Test interface of debug builds. A release build does not contain this module.

use std::cell::{Cell, RefCell};
#[cfg(unix)]
use std::collections::HashMap;
use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Write;
use std::panic::{self, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::Operation;
use crate::lock::Lock;

/// `n`: the process aborts right after its n-th file operation.
const CRASH_AFTER_FILE_OPERATION: &str = "ARGANI_TEST_CRASH_AFTER_FILE_OPERATION";
/// Path of a file holding the current time, for example `2026-12-12T09:30:00.000Z`.
const CLOCK_FILE: &str = "ARGANI_TEST_CLOCK_FILE";
/// Path of the file that gets one JSON line for every program the `runner` module starts.
const RUNNER_LOG: &str = "ARGANI_TEST_RUNNER_LOG";
/// `core`, `hook-before-normalize`, or `hook-after-normalize`: the process panics there.
const PANIC_AT: &str = "ARGANI_TEST_PANIC_AT";
/// Path of the file that gets one JSON line for every lock file that is opened, taken, or let
/// go, for how long each request waited, and for every question about the type of a file system.
const ACCESS_LOG: &str = "ARGANI_TEST_ACCESS_LOG";
#[cfg(unix)]
/// `nfs`, `ext4`, `unknown`, or `failure`: the answer about every file system.
const FILE_SYSTEM: &str = "ARGANI_TEST_FILE_SYSTEM";
#[cfg(unix)]
/// The number that this process takes for that of its account.
const USER_ID: &str = "ARGANI_TEST_USER_ID";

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

thread_local! {
    static REFUSE_NON_UTF_8: Cell<bool> = const { Cell::new(false) };
}

thread_local! {
    /// The file operations left before this thread is stopped; 0 for no stop.
    static STOP_AFTER: Cell<u64> = const { Cell::new(0) };
}

/// What unwinds out of a stopped action.
struct Stopped;

/// Runs `action` and stops it right after its `operation`-th file operation on this thread, counted
/// from 1: what it wrote stays, nothing after it runs, and the process lives on. `None` when it was
/// stopped. The stop unwinds, so locks are released as they are for a killed process.
pub fn stop_after<T>(operation: u64, action: impl FnOnce() -> T) -> Option<T> {
    STOP_AFTER.set(operation);
    let result = panic::catch_unwind(AssertUnwindSafe(action));
    STOP_AFTER.set(0);
    match result {
        Ok(value) => Some(value),
        Err(payload) if payload.is::<Stopped>() => None,
        Err(payload) => panic::resume_unwind(payload),
    }
}

/// The inode of a file and when it was made, as the inode of a deleted file may be given again.
#[cfg(unix)]
type Identity = (u64, Option<SystemTime>);

#[cfg(unix)]
fn identity(metadata: &std::fs::Metadata) -> Identity {
    use std::os::unix::fs::MetadataExt as _;

    (metadata.ino(), metadata.created().ok())
}

#[cfg(unix)]
thread_local! {
    /// How many bytes of each file are on the disk for certain.
    static DURABLE: RefCell<Option<HashMap<Identity, u64>>> = const { RefCell::new(None) };
}

/// Like `stop_after`, and then the power fails: every file below `root` keeps only the content that
/// was there before `action` or that was synced. Every rename is taken as done, which is the worst
/// case for the content of a file that was not synced before it. That a name is lost because its
/// folder was not synced is not shown here; tests of the order of operations check those syncs.
///
/// # Panics
///
/// When a file below `root` cannot be read or cut.
#[cfg(unix)]
pub fn lose_power_after<T>(root: &Path, operation: u64, action: impl FnOnce() -> T) -> Option<T> {
    let before = files_below(root).into_iter();
    let before = before.map(|(_, metadata)| (identity(&metadata), metadata.len()));
    DURABLE.set(Some(before.collect()));
    let result = stop_after(operation, action);
    let durable = DURABLE.take().unwrap_or_default();
    for (path, metadata) in files_below(root) {
        let kept = durable.get(&identity(&metadata)).copied().unwrap_or(0);
        if kept < metadata.len() {
            let file = OpenOptions::new().write(true).open(&path);
            let cut = file.and_then(|file| file.set_len(kept));
            assert!(cut.is_ok(), "{}: {cut:?}", path.display());
        }
    }
    result
}

#[cfg(unix)]
fn files_below(folder: &Path) -> Vec<(PathBuf, std::fs::Metadata)> {
    let entries = std::fs::read_dir(folder);
    assert!(entries.is_ok(), "{}: {entries:?}", folder.display());
    let mut found = Vec::new();
    for path in entries.into_iter().flatten().flatten().map(|e| e.path()) {
        match std::fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_dir() => found.extend(files_below(&path)),
            Ok(metadata) if metadata.is_file() => found.push((path, metadata)),
            _ => {}
        }
    }
    found
}

#[cfg(unix)]
fn note_durable(operation: Operation, path: &Path) {
    DURABLE.with_borrow_mut(|durable| {
        let Some(durable) = durable else { return };
        let Ok(metadata) = std::fs::metadata(path) else {
            return;
        };
        match operation {
            Operation::CreateTemporary | Operation::Write => {
                durable.remove(&identity(&metadata));
            }
            Operation::SyncFile => {
                durable.insert(identity(&metadata), metadata.len());
            }
            _ => {}
        }
    });
}

/// Runs `action` as if the file system refused names that are not UTF-8 on this thread.
pub fn refuse_non_utf8_names<T>(action: impl FnOnce() -> T) -> T {
    REFUSE_NON_UTF_8.set(true);
    let result = action();
    REFUSE_NON_UTF_8.set(false);
    result
}

pub(crate) fn check_name(path: &Path) -> std::io::Result<()> {
    if REFUSE_NON_UTF_8.get() && path.to_str().is_none() {
        return Err(std::io::ErrorKind::InvalidFilename.into());
    }
    Ok(())
}

/// Adds one line for a program that the `runner` module started to the file that
/// `ARGANI_TEST_RUNNER_LOG` names, for the process recorder of the tests.
pub(crate) fn started(command: &Command) {
    let Some(log) = std::env::var_os(RUNNER_LOG) else {
        return;
    };
    let text = |value: &OsStr| value.to_string_lossy().into_owned();
    let line = serde_json::json!({
        "program": text(command.get_program()),
        "arguments": command.get_args().map(text).collect::<Vec<_>>(),
        "directory": command.get_current_dir().map(|folder| text(folder.as_os_str())),
        "parent": std::process::id(),
    });
    record_line(&log, &line);
}

/// Adds one line to the log of `ARGANI_TEST_ACCESS_LOG`, for the recorder of the tests.
pub(crate) fn accessed(kind: &str, subject: &str, action: Option<&str>) {
    let Some(log) = std::env::var_os(ACCESS_LOG) else {
        return;
    };
    let line = serde_json::json!({"kind": kind, "subject": subject, "action": action,
        "pid": std::process::id()});
    record_line(&log, &line);
}

/// Adds how long a request waited for `lock` to the same log, whether it got the lock or not.
pub(crate) fn waited(lock: &Lock, time: Duration) {
    let Some(log) = std::env::var_os(ACCESS_LOG) else {
        return;
    };
    let line = serde_json::json!({"kind": "lock-wait", "subject": format!("{lock:?}"),
        "seconds": time.as_secs_f64(), "pid": std::process::id()});
    record_line(&log, &line);
}

/// The longest wait for a lock in a log of `ARGANI_TEST_ACCESS_LOG`; `None` when the log holds no
/// wait or cannot be read.
pub fn longest_lock_wait(log: &Path) -> Option<Duration> {
    let mut longest = None;
    for line in std::fs::read_to_string(log).ok()?.lines() {
        let line: serde_json::Value = serde_json::from_str(line).ok()?;
        if line["kind"] == "lock-wait" {
            longest = longest.max(Some(Duration::from_secs_f64(line["seconds"].as_f64()?)));
        }
    }
    longest
}

fn record_line(log: &OsStr, line: &serde_json::Value) {
    // One write, so that lines of parallel processes do not mix. Not a counted file operation.
    let written = OpenOptions::new()
        .append(true)
        .create(true)
        .open(log)
        .and_then(|mut file| file.write_all(format!("{line}\n").as_bytes()));
    // A record that is lost would let what is forbidden pass.
    if written.is_err() {
        stop(log);
    }
}

#[cfg(unix)]
pub(crate) fn file_system() -> Option<String> {
    std::env::var(FILE_SYSTEM).ok()
}

#[cfg(unix)]
pub(crate) fn user_id() -> Option<u32> {
    std::env::var(USER_ID).ok()?.parse().ok()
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
    #[cfg(unix)]
    note_durable(operation, path);
    let left = STOP_AFTER.get();
    if left > 0 {
        STOP_AFTER.set(left - 1);
        if left == 1 {
            // Not `panic!`: a stop is no failure, so the panic hook says nothing about it.
            panic::resume_unwind(Box::new(Stopped));
        }
    }
    if CRASH_AFTER.is_some_and(|last| COUNT.fetch_add(1, Ordering::SeqCst) + 1 == last) {
        crate::system::kill_this_process();
        std::process::abort();
    }
}

#[expect(
    clippy::panic,
    reason = "a test asks for this panic; debug builds only"
)]
pub(crate) fn panic_at(name: &str) {
    if std::env::var_os(PANIC_AT).is_some_and(|point| point == name) {
        std::panic::panic_any(format!("injected panic at {name}"));
    }
}

pub(crate) fn clock_now() -> Option<SystemTime> {
    let file = std::env::var_os(CLOCK_FILE)?;
    let time = std::fs::read_to_string(&file)
        .ok()
        .and_then(|text| parse_utc(text.trim()));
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
    eprintln!("cannot use the test file {}", file.display());
    std::process::abort()
}

/// The UTC form of RFC 3339: `YYYY-MM-DDTHH:MM:SS[.fraction]Z`, from 1970 on.
fn parse_utc(text: &str) -> Option<SystemTime> {
    let (date, time) = text.strip_suffix('Z')?.split_once('T')?;
    let (time, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let numbers = |text: &str, separator| -> Option<Vec<u64>> {
        text.split(separator)
            .map(|part| part.parse().ok())
            .collect()
    };
    let [year, month, day] = numbers(date, '-')?[..] else {
        return None;
    };
    let [hour, minute, second] = numbers(time, ':')?[..] else {
        return None;
    };
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 59
        || fraction.len() > 9
    {
        return None;
    }
    let nanoseconds = format!("{fraction:0<9}").parse().ok()?;
    // Howard Hinnant, `days_from_civil`: years start in March.
    let year = year - u64::from(month <= 2);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let of_era = year % 400 * 365 + year % 400 / 4 - year % 400 / 100 + of_year;
    let days = year / 400 * 146_097 + of_era - 719_468;
    let seconds = days * 86_400 + hour * 3600 + minute * 60 + second;
    Some(UNIX_EPOCH + Duration::new(seconds, nanoseconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_longest_wait_for_a_lock_in_a_log() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let log = folder.path().join("access.jsonl");
        assert_eq!(longest_lock_wait(&log), None);
        std::fs::write(&log, "{\"kind\":\"lock\"}\n")?;
        assert_eq!(longest_lock_wait(&log), None);
        let waits = [0.0, 11.5, 2.0].map(|seconds| {
            format!("{{\"kind\":\"lock-wait\",\"seconds\":{seconds:?}}}\n{{\"kind\":\"unlock\"}}\n")
        });
        std::fs::write(&log, waits.concat())?;
        assert_eq!(longest_lock_wait(&log), Some(Duration::from_millis(11_500)));
        Ok(())
    }

    #[test]
    fn stops_an_action_after_the_operation_it_is_given() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("task.json");
        let write = || crate::file::write_atomic(&file, b"{}", false);

        // After the temporary file and its content, before the rename.
        assert!(stop_after(2, write).is_none());
        assert!(!file.exists());
        assert!(stop_after(99, write).is_some_and(|result| result.is_ok()));
        assert!(file.exists());
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn keeps_only_synced_content_when_the_power_fails() -> std::io::Result<()> {
        let folder = tempfile::tempdir()?;
        let (log, old) = (folder.path().join("log"), folder.path().join("old"));
        std::fs::write(&old, "old")?;
        let append = |sync| crate::file::append_line(&log, "{}", sync);

        assert!(lose_power_after(folder.path(), 9, || append(true)).is_some());
        assert_eq!(std::fs::read_to_string(&log)?, "{}\n");
        assert!(lose_power_after(folder.path(), 9, || append(false)).is_some());
        assert_eq!(std::fs::read_to_string(&log)?, "{}\n");
        assert!(lose_power_after(folder.path(), 1, || append(true)).is_none());
        assert_eq!(std::fs::read_to_string(&log)?, "{}\n");
        assert_eq!(std::fs::read_to_string(&old)?, "old");
        Ok(())
    }

    #[test]
    fn reads_back_what_the_clock_writes() {
        for text in [
            "1970-01-01T00:00:00.000Z",
            "2000-02-29T12:34:56.007Z",
            "2026-12-31T23:59:59.999Z",
            "2027-03-01T00:00:00.000Z",
        ] {
            assert_eq!(
                parse_utc(text).map(crate::clock::rfc3339).as_deref(),
                Some(text)
            );
        }
        assert_eq!(parse_utc("2026-12-12T09:30:00+07:00"), None);
        assert_eq!(parse_utc("2026-13-12T09:30:00Z"), None);
    }
}
