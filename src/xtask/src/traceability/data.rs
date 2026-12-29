//! `src/xtask/data/requirements.json`: the identifiers of the requirement package.

use std::collections::BTreeSet;

use serde::Deserialize;

use super::markers::{self, Marker, Suite};

#[derive(Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Requirements {
    schema_version: u32,
    #[expect(dead_code, reason = "required by the file format")]
    package_version: String,
    pub items: Vec<Item>,
    pub checklist: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Item {
    pub id: String,
    prd: String,
    /// `null` for a metric; the key itself is required.
    #[serde(deserialize_with = "Option::deserialize")]
    pub priority: Option<Priority>,
    pub status: Status,
    pub enforced: bool,
    #[serde(default)]
    pub verification: Vec<Verification>,
}

#[derive(Deserialize, Debug)]
pub enum Priority {
    Must,
    Should,
    Could,
}

#[derive(Deserialize, Debug, PartialEq)]
pub enum Status {
    Diusulkan,
    Disetujui,
    Dihapus,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Verification {
    pub suite: Suite,
    #[expect(dead_code, reason = "a test location does not tell its platforms")]
    platforms: Platforms,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Platforms {
    Named(#[expect(dead_code, reason = "only its form is checked")] NamedPlatforms),
    Targets(#[expect(dead_code, reason = "only its form is checked")] Vec<String>),
}

#[derive(Deserialize)]
#[serde(rename_all = "lowercase")]
enum NamedPlatforms {
    All,
    Reference,
}

/// The enforced identifiers of an older file, which may have another shape.
pub fn enforced_identifiers(text: &str) -> Option<Vec<String>> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    let items = value.get("items")?.as_array()?;
    Some(
        items
            .iter()
            .filter(|item| item["enforced"] == true)
            .filter_map(|item| item["id"].as_str().map(str::to_owned))
            .collect(),
    )
}

/// Parses the file and checks what the types cannot express.
pub fn parse(text: &str) -> Result<Requirements, String> {
    let requirements: Requirements = serde_json::from_str(text).map_err(|e| e.to_string())?;
    if requirements.schema_version != 1 {
        return Err("schemaVersion must be 1".into());
    }
    let mut seen = BTreeSet::new();
    for item in &requirements.items {
        let id = &item.id;
        if !markers::is_identifier(id) {
            return Err(format!("'{id}' is not a requirement identifier"));
        }
        if !seen.insert(id) {
            return Err(format!("'{id}' is listed twice"));
        }
        let number = item.prd.strip_prefix("PRD-").unwrap_or_default();
        if number.len() != 2 || !number.bytes().all(|b| b.is_ascii_digit()) {
            return Err(format!("'{id}' has the prd '{}'", item.prd));
        }
    }
    for entry in &requirements.checklist {
        if !matches!(
            markers::parse(entry),
            Some(Ok((Marker::Requirements(_), None)))
        ) {
            return Err(format!(
                "checklist entry '{entry}' is not a requirement marker"
            ));
        }
    }
    Ok(requirements)
}
