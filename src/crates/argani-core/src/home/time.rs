//! The UTC times in the files of the Argani home, `YYYY-MM-DDTHH:MM:SS.sssZ`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use jiff::civil::Date;
use serde::de::{Deserialize, Deserializer, Error};
use serde::ser::{Serialize, Serializer};

/// Exactly `YYYY-MM-DD` of a real date after year 0.
pub(crate) fn is_date(value: &str) -> bool {
    value.len() == 10
        && !value.starts_with("0000")
        && value
            .parse::<Date>()
            .is_ok_and(|date| date.to_string() == value)
}

/// A time with the precision that the files keep: milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(SystemTime);

impl Timestamp {
    pub fn time(self) -> SystemTime {
        self.0
    }

    /// A time as the files write it, or any other RFC 3339 time.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let time = text.parse::<jiff::Timestamp>().ok()?;
        SystemTime::try_from(time).ok().map(Self::from)
    }

    /// The time as artifacts write it, without the milliseconds (PRD-03 10.3).
    pub fn to_seconds(self) -> String {
        let time = jiff::Timestamp::try_from(self.0).unwrap_or_default();
        format!("{time:.0}")
    }

    /// The UTC date, `YYYY-MM-DD`.
    pub fn date(self) -> String {
        let mut text = self.to_string();
        text.truncate(10);
        text
    }
}

impl From<SystemTime> for Timestamp {
    fn from(time: SystemTime) -> Self {
        let since_epoch = time.duration_since(UNIX_EPOCH).unwrap_or_default();
        let milliseconds = since_epoch.subsec_millis();
        Self(
            UNIX_EPOCH
                + Duration::new(since_epoch.as_secs(), 0)
                + Duration::from_millis(milliseconds.into()),
        )
    }
}

impl std::fmt::Display for Timestamp {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let time = jiff::Timestamp::try_from(self.0).unwrap_or_default();
        write!(formatter, "{time:.3}")
    }
}

impl Serialize for Timestamp {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Timestamp {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).ok_or_else(|| D::Error::custom("not a time"))
    }
}
