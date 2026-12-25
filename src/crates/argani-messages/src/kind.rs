use serde::Deserialize;

/// Kind of a catalog entry. It decides which texts the entry holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Success,
    Info,
    Warning,
    Error,
    Rejection,
    Progress,
    Summary,
    /// Values for `{rule}` and `{allowed}` of the `write-denied` entry.
    Fill,
    Violation,
    Label,
    NeedsHuman,
}
