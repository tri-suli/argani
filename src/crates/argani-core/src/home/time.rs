//! The UTC times in the files of the Argani home, `YYYY-MM-DDTHH:MM:SS.sssZ`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argani_platform::clock;
use serde::de::{Deserialize, Deserializer, Error};
use serde::ser::{Serialize, Serializer};

/// A time with the precision that the files keep: milliseconds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Timestamp(SystemTime);

impl Timestamp {
    pub fn time(self) -> SystemTime {
        self.0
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
        formatter.write_str(&clock::rfc3339(self.0))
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
        clock::parse_rfc3339(&text)
            .map(Self)
            .ok_or_else(|| D::Error::custom("not a UTC time"))
    }
}
