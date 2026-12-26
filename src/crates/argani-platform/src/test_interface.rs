//! Test interface of debug builds. A release build does not contain this module.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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
    eprintln!("cannot use the clock file {}", file.display());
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
