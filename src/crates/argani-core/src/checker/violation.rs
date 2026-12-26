//! A broken rule, with what a person or an Agent needs to repair it.

use argani_messages::{Body, Key, Language, entry, fill};

/// One broken rule of one file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Violation {
    /// Key of the rule and of its catalog text.
    pub key: Key,
    /// Path inside the task folder.
    pub file: String,
    pub line: Option<usize>,
    /// `n` of the `AC-n` concerned.
    pub ac: Option<u32>,
    pub(super) values: Vec<(&'static str, String)>,
}

impl Violation {
    pub(super) fn new(key: Key, file: &str) -> Self {
        Self {
            key,
            file: file.to_owned(),
            line: None,
            ac: None,
            values: vec![("file", file.to_owned())],
        }
    }

    /// The catalog text of the rule in `language`, with its values filled in.
    pub fn message(&self, language: Language) -> String {
        let values: Vec<(&str, &str)> = self
            .values
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        entry(language, self.key)
            .and_then(|entry| match &entry.body {
                Body::Text { text } => fill(text, &values).ok(),
                _ => None,
            })
            .unwrap_or_default()
    }
}

/// The violations found in one file.
pub(super) struct Report {
    file: String,
    pub(super) found: Vec<Violation>,
}

impl Report {
    pub(super) fn new(file: String) -> Self {
        Self {
            file,
            found: Vec::new(),
        }
    }

    pub(super) fn add(&mut self, key: Key) -> Entry<'_> {
        let index = self.found.len();
        self.found.push(Violation::new(key, &self.file));
        Entry(&mut self.found[index])
    }
}

/// A violation being described.
pub(super) struct Entry<'a>(&'a mut Violation);

impl Entry<'_> {
    pub(super) fn line(self, line: impl Into<Option<usize>>) -> Self {
        self.0.line = line.into();
        self
    }

    /// Names the criterion, which also fills `{ac}`.
    pub(super) fn ac(self, number: u32) -> Self {
        self.0.ac = Some(number);
        self.value("ac", format!("AC-{number}"))
    }

    pub(super) fn value(self, name: &'static str, value: impl Into<String>) -> Self {
        self.0.values.push((name, value.into()));
        self
    }
}

#[cfg(test)]
mod tests {
    use argani_messages::{Language, key};

    use super::Violation;

    #[test]
    fn gives_no_text_for_a_key_that_is_no_violation() {
        let violation = Violation::new(key::ARTIFACT_INVALID, "intent.md");
        assert_eq!(violation.message(Language::En), "");
    }
}
