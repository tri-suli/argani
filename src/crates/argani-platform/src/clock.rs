//! The only reader of the wall clock, so that a debug build can replace it.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

const SECONDS_PER_DAY: u64 = 86_400;

pub fn now() -> SystemTime {
    #[cfg(debug_assertions)]
    if let Some(time) = crate::test_interface::clock_now() {
        return time;
    }
    SystemTime::now()
}

/// The real time, to compare with file modification times.
pub(crate) fn file_age_now() -> SystemTime {
    // The file system stamps files with the real clock, whatever the fake clock says.
    SystemTime::now()
}

/// A wait that does not depend on another process. Under the fake clock it only advances the time.
pub fn sleep(duration: Duration) {
    #[cfg(debug_assertions)]
    if crate::test_interface::clock_advance(duration) {
        return;
    }
    std::thread::sleep(duration);
}

/// UTC with milliseconds, for example `2026-12-12T09:30:00.000Z`. Times before 1970 become 1970.
pub fn rfc3339(time: SystemTime) -> String {
    let since_epoch = time.duration_since(UNIX_EPOCH).unwrap_or_default();
    let seconds = since_epoch.as_secs();
    let (year, month, day) = date_of_day(seconds / SECONDS_PER_DAY);
    let of_day = seconds % SECONDS_PER_DAY;
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{:03}Z",
        of_day / 3600,
        of_day / 60 % 60,
        of_day % 60,
        since_epoch.subsec_millis()
    )
}

/// Gregorian date of a day counted from 1970-01-01 (Howard Hinnant, `civil_from_days`).
fn date_of_day(day: u64) -> (u64, u64, u64) {
    let shifted = day + 719_468;
    let era = shifted / 146_097;
    let of_era = shifted % 146_097;
    let year_of_era = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    // Months are counted from March, so that the leap day is the last day of the year.
    let from_march = (5 * of_year + 2) / 153;
    let day_of_month = of_year - (153 * from_march + 2) / 5 + 1;
    let month = if from_march < 10 {
        from_march + 3
    } else {
        from_march - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    (year, month, day_of_month)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_across_leap_days() {
        let at = |milliseconds| rfc3339(UNIX_EPOCH + Duration::from_millis(milliseconds));

        assert_eq!(at(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(at(951_827_696_007), "2000-02-29T12:34:56.007Z");
        assert_eq!(at(1_798_761_599_999), "2026-12-31T23:59:59.999Z");
    }
}
