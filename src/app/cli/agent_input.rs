//! The JSON input of an Agent (FR-ARC-009, PRD-04 10.12). Pure functions that give `None` for
//! what does not have the form of its subcommand; the fuzz targets compile this file.

use argani_core::actions::SplitReport;
use argani_core::home::SplitPart;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Split {
    parts: Vec<SplitPart>,
    cannot_split: Option<String>,
    criteria_count: Option<u32>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimeLimit {
    pub limit: String,
    pub reason: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkReport {
    pub code: String,
    pub kind: String,
    pub reason: String,
}

/// PRD-04 10.12.4: parts from number 2, or why there are none.
pub fn split(text: &str) -> Option<SplitReport> {
    let split: Split = serde_json::from_str(text).ok()?;
    // `SplitPart` also reads the history, where an unknown field is kept out of the way.
    let raw: serde_json::Value = serde_json::from_str(text).ok()?;
    let known = raw.get("parts")?.as_array()?.iter().all(|part| {
        let fields = part.as_object().into_iter().flatten();
        fields
            .map(|(name, _)| name.as_str())
            .all(|name| ["index", "description", "reason", "after"].contains(&name))
    });
    let complete = known
        && split.parts.is_empty() == split.cannot_split.is_some()
        && split.criteria_count != Some(0)
        && split.cannot_split.as_deref().map(str::trim) != Some("")
        && (split.cannot_split.is_none() || split.criteria_count.is_some())
        && split
            .parts
            .iter()
            .all(|part| part.index >= 2 && !part.description.trim().is_empty());
    complete.then_some(SplitReport {
        parts: split.parts,
        cannot_split: split.cannot_split,
        criteria_count: split.criteria_count,
    })
}

/// PRD-04 10.12.5. The action judges the values.
pub fn time_limit(text: &str) -> Option<TimeLimit> {
    serde_json::from_str(text).ok()
}

/// PRD-04 10.12.6. The action judges the values.
pub fn link(text: &str) -> Option<LinkReport> {
    serde_json::from_str(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_a_split_that_has_parts_or_a_reason() {
        let part = r#"{"index":2,"description":"x","reason":"ac-limit","after":["origin"]}"#;
        assert!(split(&format!(r#"{{"parts":[{part}]}}"#)).is_some());
        assert!(split(r#"{"parts":[],"cannotSplit":"x","criteriaCount":14}"#).is_some());
        for refused in [
            r#"{"parts":[]}"#,
            r#"{"parts":[],"cannotSplit":"x"}"#,
            r#"{"parts":[],"cannotSplit":"x","criteriaCount":1,"more":1}"#,
            "[]",
        ] {
            assert!(split(refused).is_none(), "{refused}");
        }
    }
}
