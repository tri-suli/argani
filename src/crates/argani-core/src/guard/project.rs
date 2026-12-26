//! The two values of `project.json` that a hook reads (FR-HOK-009).

use std::fs;

use argani_messages::Language;
use serde_json::Value;

use crate::home::ArganiHome;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInfo {
    pub language: Language,
    /// Of the task codes; `None` when it cannot be read.
    pub prefix: Option<String>,
    /// The names of the scopes that the project adds to the catalog.
    pub scopes: Vec<String>,
}

/// English and no prefix when the file does not say.
pub fn project_info(home: &ArganiHome, project: &str) -> ProjectInfo {
    let document: Value = fs::read(home.project_file(project))
        .ok()
        .and_then(|content| serde_json::from_slice(&content).ok())
        .unwrap_or_default();
    let text = |key| document.get(key).and_then(Value::as_str);
    ProjectInfo {
        language: match text("language") {
            Some("indonesian") => Language::Id,
            _ => Language::En,
        },
        prefix: text("prefix").map(str::to_owned),
        scopes: document
            .get("scopes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|scope| scope.get("name")?.as_str().map(str::to_owned))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::guard::testing::Fixture;

    // req: FR-HOK-009 AC 4
    #[test]
    fn falls_back_to_english() {
        let fixture = Fixture::new();
        let file = fixture.home.project_file("web");
        let read = || project_info(&fixture.home, "web");
        assert_eq!(read().language, Language::En);

        for content in ["{", "{}", "{\"language\":\"german\"}", "[1]"] {
            fs::write(&file, content).unwrap();
            assert_eq!(read().language, Language::En, "{content}");
        }
        fs::write(&file, "{\"language\":\"indonesian\",\"prefix\":\"WEB\"}").unwrap();
        let expected = ProjectInfo {
            language: Language::Id,
            prefix: Some("WEB".to_owned()),
            scopes: Vec::new(),
        };
        assert_eq!(read(), expected);
    }
}
