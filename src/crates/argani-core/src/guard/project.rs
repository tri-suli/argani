//! What a hook reads of `project.json` (FR-HOK-009), and the language of the messages about a task.

use std::fs;

use argani_messages::Language;
use serde_json::Value;

use crate::home::{ArganiHome, FoundTask, TaskData, message_language};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectInfo {
    pub language: Language,
    /// Of the task codes; `None` when it cannot be read.
    pub prefix: Option<String>,
    /// The names of the scopes that the project adds to the catalog.
    pub scopes: Vec<String>,
}

/// The file as it is, also when a rule of the configuration refuses it.
fn document(home: &ArganiHome, project: &str) -> Value {
    fs::read(home.project_file(project))
        .ok()
        .and_then(|content| serde_json::from_slice(&content).ok())
        .unwrap_or_default()
}

/// The language of what a subcommand says about `task`. A hook does not use it: only
/// `project.json` decides its language (FR-HOK-009).
///
/// shortcut: the language setting of Claude Code is not read; read it before `requestLanguage`
/// once the report of `intake` stores one.
pub fn task_language(home: &ArganiHome, task: &FoundTask) -> Language {
    let document = document(home, &task.project);
    let named = document.get("language").and_then(Value::as_str);
    let data = match named {
        Some(_) => None,
        None => TaskData::read(&task.folder, &task.code).ok(),
    };
    message_language(named, data.as_ref())
}

/// English and no prefix when the file does not say.
pub fn project_info(home: &ArganiHome, project: &str) -> ProjectInfo {
    let document = document(home, project);
    let text = |key| document.get(key).and_then(Value::as_str);
    ProjectInfo {
        language: message_language(text("language"), None),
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
        fs::write(
            &file,
            "{\"language\":\"indonesian\",\"prefix\":\"WEB\",\"scopes\":[{\"name\":\"a\"},{}]}",
        )
        .unwrap();
        let expected = ProjectInfo {
            language: Language::Id,
            prefix: Some("WEB".to_owned()),
            scopes: vec!["a".to_owned()],
        };
        assert_eq!(read(), expected);
    }
}
