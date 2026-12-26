//! Message catalog of Argani, the only place where text for people is composed.
//!
//! Code names an entry only through the generated constants:
//!
//! ```
//! use argani_messages::{Language, entry, key};
//! assert!(entry(Language::En, key::TASK_EXISTS).is_some());
//! ```
//!
//! so a key that is not in the catalog does not compile:
//!
//! ```compile_fail,E0425
//! let _ = argani_messages::key::NOT_IN_THE_CATALOG;
//! ```

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

#[cfg(test)]
mod check;
mod kind;
mod template;

pub use kind::Kind;

/// Language of a message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    En,
    Id,
}

/// Name of a catalog entry; the values are in [`key`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Key(&'static str);

impl Key {
    /// The key as written in the catalog files and in the machine output.
    pub fn name(self) -> &'static str {
        self.0
    }
}

/// Name of a cause that selects one `context` text; the values are in [`cause`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cause(&'static str);

pub mod key {
    use super::Key;
    include!(concat!(env!("OUT_DIR"), "/keys.rs"));
}

pub mod cause {
    use super::Cause;
    include!(concat!(env!("OUT_DIR"), "/causes.rs"));
}

#[derive(Debug, Deserialize)]
pub struct Entry {
    pub kind: Kind,
    #[serde(flatten)]
    pub body: Body,
}

/// Texts of an entry. Fill them with [`fill`] before showing them.
#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Body {
    CauseAction { cause: String, action: String },
    Text { text: String },
    NeedsHuman { question: String, context: Context },
}

#[derive(Debug, Deserialize)]
#[serde(untagged)]
pub enum Context {
    Single(String),
    ByCause(BTreeMap<String, String>),
}

impl Context {
    /// The text for `cause`; `None` if this context does not depend on that cause.
    pub fn for_cause(&self, cause: Cause) -> Option<&str> {
        match self {
            Context::Single(_) => None,
            Context::ByCause(texts) => texts.get(cause.0).map(String::as_str),
        }
    }
}

type Catalog = BTreeMap<String, Entry>;

/// The build script has already rejected any file that does not parse.
fn parse(json: &str) -> Catalog {
    serde_json::from_str(json).unwrap_or_default()
}

fn catalog(language: Language) -> &'static Catalog {
    static EN: LazyLock<Catalog> =
        LazyLock::new(|| parse(include_str!("../resources/messages/en.json")));
    static ID: LazyLock<Catalog> =
        LazyLock::new(|| parse(include_str!("../resources/messages/id.json")));
    match language {
        Language::En => &EN,
        Language::Id => &ID,
    }
}

/// The entry of `key`. The build guarantees one for every constant in [`key`].
pub fn entry(language: Language, key: Key) -> Option<&'static Entry> {
    catalog(language).get(key.0)
}

/// Puts `values` into the placeholders of a catalog text. Values are not expanded again.
/// The error names the placeholder that has no value.
pub fn fill(text: &str, values: &[(&str, &str)]) -> Result<String, String> {
    let mut filled = String::new();
    for (literal, placeholder) in template::segments(text)? {
        filled.push_str(literal);
        if let Some(name) = placeholder {
            let (_, value) = values
                .iter()
                .find(|(candidate, _)| *candidate == name)
                .ok_or_else(|| format!("no value for placeholder `{name}`"))?;
            filled.push_str(value);
        }
    }
    Ok(filled)
}

/// The two texts of a cause and action entry, filled.
pub fn cause_action(
    language: Language,
    key: Key,
    values: &[(&str, &str)],
) -> Option<(String, String)> {
    let Body::CauseAction { cause, action } = &entry(language, key)?.body else {
        return None;
    };
    fill(cause, values).ok().zip(fill(action, values).ok())
}

/// A text that is a label, filled.
pub fn label(language: Language, key: Key, values: &[(&str, &str)]) -> Option<String> {
    match &entry(language, key)?.body {
        Body::Text { text } => fill(text, values).ok(),
        _ => None,
    }
}

/// The form shown to a person: the state and the cause, then the next step (PRD-02 7.2.2).
/// `state` is one of the `state-*` labels.
pub fn shown(language: Language, state: Key, key: Key, values: &[(&str, &str)]) -> Option<String> {
    // A value may come from outside: none of its control characters reaches the terminal.
    // Marks of the writing direction stay: they belong to names in some languages.
    let printable: Vec<(&str, String)> = values
        .iter()
        .map(|(name, value)| (*name, value.replace(char::is_control, " ")))
        .collect();
    let values: Vec<(&str, &str)> = printable
        .iter()
        .map(|(name, value)| (*name, value.as_str()))
        .collect();
    let (cause, action) = cause_action(language, key, &values)?;
    let state = label(language, state, &[])?;
    let next = label(language, key::NEXT_STEP_LABEL, &[])?;
    Some(format!("{state}: {cause}\n{next} {action}"))
}

/// The shown form of a refusal.
pub fn refusal(language: Language, key: Key, values: &[(&str, &str)]) -> Option<String> {
    shown(language, key::STATE_REFUSED, key, values)
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::{Body, Context, Kind, Language, catalog, cause, entry, fill, key};

    const LANGUAGES: [Language; 2] = [Language::En, Language::Id];

    fn texts(body: &Body) -> Vec<&str> {
        match body {
            Body::CauseAction { cause, action } => vec![cause, action],
            Body::Text { text } => vec![text],
            Body::NeedsHuman { question, context } => {
                let mut texts = vec![question.as_str()];
                match context {
                    Context::Single(text) => texts.push(text),
                    Context::ByCause(by_cause) => {
                        texts.extend(by_cause.values().map(String::as_str));
                    }
                }
                texts
            }
        }
    }

    /// Every text of both languages with its key.
    fn all_texts() -> impl Iterator<Item = (&'static str, &'static str)> {
        LANGUAGES.into_iter().flat_map(|language| {
            catalog(language).iter().flat_map(|(name, entry)| {
                texts(&entry.body)
                    .into_iter()
                    .map(move |text| (name.as_str(), text))
            })
        })
    }

    // req: FR-UXF-009 AC 1, NFR-UXF-007
    #[test]
    fn has_every_entry_with_the_texts_of_its_kind() {
        for language in LANGUAGES {
            let count = |kind| {
                catalog(language)
                    .values()
                    .filter(|entry| entry.kind == kind)
                    .count()
            };
            assert_eq!(catalog(language).len(), 357);
            assert_eq!(count(Kind::Violation), 57);
            assert_eq!(count(Kind::Fill), 14);
            assert_eq!(count(Kind::NeedsHuman), 11);
            assert_eq!(count(Kind::Label), 143);
            for (name, entry) in catalog(language) {
                let fits = match entry.body {
                    Body::Text { .. } => matches!(entry.kind, Kind::Violation | Kind::Label),
                    Body::NeedsHuman { .. } => entry.kind == Kind::NeedsHuman,
                    Body::CauseAction { .. } => {
                        !matches!(entry.kind, Kind::Violation | Kind::Label | Kind::NeedsHuman)
                    }
                };
                assert!(fits, "{name}");
            }
        }
        assert!(all_texts().all(|(_, text)| !text.trim().is_empty()));
    }

    // req: NFR-UXF-006, FR-QAS-005 AC 3
    #[test]
    fn has_no_ansi_codes_or_emoji() {
        for (name, text) in all_texts() {
            let decorated = text.chars().any(|c| {
                c.is_control()
                    || matches!(c,
                        '\u{200D}' | '\u{FE0F}' | '\u{2300}'..='\u{27BF}'
                        | '\u{2B00}'..='\u{2BFF}' | '\u{1F000}'..)
            });
            assert!(!decorated, "{name}: {text}");
        }
    }

    // req: NFR-UXF-008
    #[test]
    fn uses_the_fixed_terms() {
        for (name, text) in all_texts() {
            // This text names the `by` value of a handover step, which is `argani`.
            if name == "project-config-invalid-problem-handover-order" {
                continue;
            }
            // Lowercase "argani" is only for identifiers: paths, commands, values and the "argani home".
            for (start, word) in text.match_indices("argani") {
                let (before, after) = (&text[..start], &text[start + word.len()..]);
                let identifier = before.ends_with(['/', '.', '@', '`', '<'])
                    || after.starts_with([':', '@'])
                    || [" home", " office", " bin"]
                        .iter()
                        .any(|next| after.starts_with(next))
                    || [" command", " terminal"]
                        .iter()
                        .any(|next| after.starts_with(next))
                    || ["Perintah ", "perintah ", "berisi ", " an "]
                        .iter()
                        .any(|previous| before.ends_with(previous));
                assert!(identifier, "{name}: {text}");
            }
        }
    }

    // req: FR-ARC-011 AC 3
    #[test]
    fn matches_the_texts_fixed_for_the_architecture_entries() -> Result<(), serde_json::Error> {
        let expected: Value = serde_json::from_str(include_str!(
            "../../../tests/server/fixtures/message-catalog/architecture-entries.json"
        ))?;
        let english: Value = serde_json::from_str(include_str!("../resources/messages/en.json"))?;
        let indonesian: Value =
            serde_json::from_str(include_str!("../resources/messages/id.json"))?;
        let entries = expected.as_object().into_iter().flatten();
        assert_eq!(entries.clone().count(), 10);
        for (name, texts) in entries {
            assert_eq!(english[name], texts["en"], "{name}");
            assert_eq!(indonesian[name], texts["id"], "{name}");
        }
        Ok(())
    }

    // req: FR-HOK-017 AC 2
    #[test]
    fn shows_a_refusal_as_state_cause_and_next_step() {
        let text = super::refusal(Language::Id, key::HOOK_TEXT_MARKER_LINE, &[("marker", "X")])
            .unwrap_or_default();
        assert!(
            text.starts_with("Ditolak: ") && text.contains("\nLangkah berikut: "),
            "{text}"
        );
        assert_eq!(super::refusal(Language::En, key::STATE_REFUSED, &[]), None);
        assert_eq!(
            super::refusal(Language::En, key::HOOK_TEXT_MARKER_LINE, &[]),
            None
        );
    }

    #[test]
    fn serves_the_embedded_indonesian_text() {
        let text = entry(Language::Id, key::OFFICE_STOPPED).map(|entry| texts(&entry.body));
        assert_eq!(
            text,
            Some(vec![
                "Office dihentikan.",
                "Jalankan lagi dengan argani office."
            ])
        );
    }

    #[test]
    fn selects_the_context_of_a_cause() {
        let text =
            entry(Language::En, key::NEEDS_HUMAN_HANDOVER_UNCERTAIN).and_then(|entry| match &entry
                .body
            {
                Body::NeedsHuman { context, .. } => context.for_cause(cause::STEP_PROBLEM),
                _ => None,
            });
        assert_eq!(text, Some("The step {step} uses {tool}, which {problem}."));
    }

    #[test]
    fn fills_placeholders_once_and_keeps_literal_braces() {
        assert_eq!(
            fill("{{\"a\": {a}}} {b}", &[("a", "{b}"), ("b", "2")]),
            Ok("{\"a\": {b}} 2".to_owned())
        );
    }

    // req: FR-UXF-009
    #[test]
    fn refuses_to_leave_a_placeholder_unfilled() {
        assert_eq!(
            fill("{task} {title}", &[("task", "WEB-1")]),
            Err("no value for placeholder `title`".to_owned())
        );
    }
}
