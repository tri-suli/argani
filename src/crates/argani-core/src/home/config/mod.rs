//! `project.json`: its identity keys, its configuration keys, and their validation (FR-BRD-002,
//! FR-BRD-004, FR-BRD-006). Every reader of the file uses these rules.

mod checker;
mod rules;
#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};

use argani_messages::key;
pub(crate) use rules::{CATALOG_SCOPES, minutes};

use serde_json::{Map, Value};

use super::violation::Violation;
use checker::Checker;

pub const PROJECT_SCHEMA_VERSION: u64 = 1;
/// Larger files and deeper documents are unreadable (FR-BRD-006, proposed values).
pub const MAXIMUM_SIZE: usize = 1_000_000;
const MAXIMUM_DEPTH: usize = 16;

/// `Risk:` of an intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    Low,
    Medium,
    High,
}

impl Risk {
    /// The word of `Risk:` and of the keys of `timeLimits`.
    pub fn name(self) -> &'static str {
        rules::RISKS[self as usize]
    }
}

/// A project whose identity can be read. Invalid values are listed and not used.
#[derive(Clone, Debug, PartialEq)]
pub struct Project {
    /// The name of the project folder.
    pub name: String,
    pub prefix: String,
    /// The registered directories: real paths, NFC.
    pub paths: Vec<PathBuf>,
    pub violations: Vec<Violation>,
    settings: Map<String, Value>,
}

impl Project {
    /// The value of a configuration key; `None` when it is absent or invalid, so that the caller
    /// applies the default of the product.
    pub fn setting(&self, key: &str) -> Option<&Value> {
        self.settings.get(key)
    }

    pub(crate) fn language(&self) -> Option<&str> {
        self.setting("language")?.as_str()
    }

    /// The `acLimit` of the project, when it sets one.
    pub(crate) fn criteria_limit(&self) -> Option<u32> {
        self.setting("acLimit")?
            .as_u64()
            .and_then(|limit| u32::try_from(limit).ok())
    }

    /// The names of the `humanActionReasons` that the project adds.
    pub(crate) fn human_reasons(&self) -> Vec<&str> {
        self.setting("humanActionReasons")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|reason| reason["name"].as_str())
            .collect()
    }

    /// The `timeLimits` value for the risk of a task, in minutes.
    pub fn time_limit_minutes(&self, risk: Risk) -> u64 {
        self.time_limit_at(risk as usize)
    }

    /// The limit that only the human may pass, in minutes.
    pub fn time_limit_maximum(&self) -> u64 {
        self.time_limit_at(rules::RISKS.len())
    }

    fn time_limit_at(&self, index: usize) -> u64 {
        let own = self
            .setting("timeLimits")
            .and_then(|limits| limits.get(rules::LIMIT_KEYS[index]))
            .and_then(Value::as_str);
        rules::minutes(own.unwrap_or(rules::DEFAULT_LIMITS[index])).unwrap_or_default()
    }
}

/// Why the identity of a project cannot be read.
#[derive(Clone, Debug, PartialEq)]
pub enum Unreadable {
    /// Written by a newer version of Argani: never overwritten.
    Newer {
        found: u64,
    },
    Invalid(Vec<Violation>),
}

/// Validates the content of `projects/<folder>/project.json`. `check_models` also judges the
/// model names, which only `/argani:init` and the factory do (FR-BRD-006).
pub fn parse(
    content: &[u8],
    folder: &str,
    home: &Path,
    check_models: bool,
) -> Result<Project, Unreadable> {
    let document =
        read_document(content).map_err(|violation| Unreadable::Invalid(vec![violation]))?;
    match document.get("schemaVersion") {
        None => {
            let folder = home.join("projects").join(folder);
            let legacy = Violation::new(
                "schemaVersion",
                key::PROJECT_CONFIG_INVALID_PROBLEM_LEGACY_DATA,
            );
            return Err(Unreadable::Invalid(vec![
                legacy.with("path", folder.display()),
            ]));
        }
        Some(version) => {
            if let Some(found) = version.as_u64().filter(|v| *v > PROJECT_SCHEMA_VERSION) {
                return Err(Unreadable::Newer { found });
            }
        }
    }
    let mut checker = Checker::default();
    let settings = rules::judge(&mut checker, &document, folder, home, check_models);
    let prefix = document.get("prefix").and_then(Value::as_str);
    let paths = document
        .get("paths")
        .and_then(Value::as_array)
        .and_then(|list| {
            list.iter()
                .map(|path| path.as_str().map(PathBuf::from))
                .collect::<Option<Vec<_>>>()
        });
    match (document.get("name").and_then(Value::as_str), prefix, paths) {
        (Some(_), Some(prefix), Some(paths)) => Ok(Project {
            name: folder.to_owned(),
            prefix: prefix.to_owned(),
            paths,
            violations: checker.violations,
            settings,
        }),
        _ => Err(Unreadable::Invalid(checker.violations)),
    }
}

fn read_document(content: &[u8]) -> Result<Map<String, Value>, Violation> {
    const FILE: &str = "(file)";
    let above_limit = |value: usize, limit: usize| {
        Violation::new(FILE, key::PROJECT_CONFIG_INVALID_PROBLEM_ABOVE_LIMIT)
            .with("value", value)
            .with("limit", limit)
    };
    if content.len() > MAXIMUM_SIZE {
        return Err(above_limit(content.len(), MAXIMUM_SIZE));
    }
    let value: Value = serde_json::from_slice(content).map_err(|error| {
        Violation::new(FILE, key::PROJECT_CONFIG_INVALID_PROBLEM_INVALID_JSON)
            .with("line", error.line())
            .with("column", error.column())
    })?;
    let depth = depth(&value);
    if depth > MAXIMUM_DEPTH {
        return Err(above_limit(depth, MAXIMUM_DEPTH));
    }
    match value {
        Value::Object(document) => Ok(document),
        _ => Err(
            Violation::new(FILE, key::PROJECT_CONFIG_INVALID_PROBLEM_WRONG_TYPE)
                .with("expected", "object"),
        ),
    }
}

/// Levels of objects and lists.
fn depth(value: &Value) -> usize {
    match value {
        Value::Array(list) => 1 + list.iter().map(depth).max().unwrap_or(0),
        Value::Object(map) => 1 + map.values().map(depth).max().unwrap_or(0),
        _ => 0,
    }
}
