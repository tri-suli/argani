//! One problem of a value in a file, rendered from the catalog.

use argani_messages::{Body, Key, Language, entry, fill, key};

/// A violation of `project.json`: where it is, which problem, and what the problem text needs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// Path of the key inside the document, for example `timeLimits.high`.
    pub key: String,
    /// The `project-config-invalid-problem-*` label.
    pub problem: Key,
    pub values: Vec<(&'static str, String)>,
    /// The most similar known key, for an unknown one.
    pub suggestion: Option<&'static str>,
}

impl Violation {
    pub(super) fn new(key: impl Into<String>, problem: Key) -> Self {
        Self {
            key: key.into(),
            problem,
            values: Vec::new(),
            suggestion: None,
        }
    }

    pub(super) fn with(mut self, name: &'static str, value: impl ToString) -> Self {
        self.values.push((name, value.to_string()));
        self
    }

    /// What is wrong, without the key.
    pub fn problem_text(&self, language: Language) -> String {
        let values: Vec<(&str, &str)> = self
            .values
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        label(language, self.problem, &values)
    }

    /// The known key that an unknown one resembles, as the catalog words it.
    pub fn suggestion_text(&self, language: Language) -> Option<String> {
        self.suggestion.map(|similar| {
            let values = [("similarKey", similar)];
            label(language, key::PROJECT_CONFIG_INVALID_SUGGESTION, &values)
        })
    }

    /// `key {key}: {problem}{suggestion}` in `language`.
    pub fn text(&self, language: Language) -> String {
        let problem = self.problem_text(language);
        let suggestion = self.suggestion_text(language).unwrap_or_default();
        let values = [
            ("key", self.key.as_str()),
            ("problem", &problem),
            ("suggestion", &suggestion),
        ];
        label(language, key::PROJECT_CONFIG_INVALID_VIOLATION, &values)
    }
}

/// The filled text of a label; empty when `key` is not a label.
fn label(language: Language, key: Key, values: &[(&str, &str)]) -> String {
    match entry(language, key).map(|entry| &entry.body) {
        Some(Body::Text { text }) => fill(text, values).unwrap_or_default(),
        _ => String::new(),
    }
}
