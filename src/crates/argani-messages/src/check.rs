//! Rules the two catalog files must satisfy. Run by the build script; tested as a library module.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use std::marker::PhantomData;

use serde::Deserialize;
use serde::de::value::Error as ValueError;
use serde::de::{Deserializer, IgnoredAny, IntoDeserializer, MapAccess, Visitor};

use crate::kind::Kind;
use crate::template::segments;

/// Names the generated constants are made from.
#[derive(Debug, Default)]
pub(crate) struct Names {
    pub(crate) keys: BTreeSet<String>,
    pub(crate) causes: BTreeSet<String>,
}

/// Placeholder names per text of one entry (`text`, `cause`, `context.<name>`, ...).
type Placeholders = BTreeMap<String, BTreeSet<String>>;

/// A JSON object in file order that keeps repeated names, which `serde_json::Value` silently drops.
struct Ordered<T>(Vec<(String, T)>);

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct OrderedVisitor<T>(PhantomData<T>);

        impl<'de, T: Deserialize<'de>> Visitor<'de> for OrderedVisitor<T> {
            type Value = Ordered<T>;

            fn expecting(&self, formatter: &mut fmt::Formatter) -> fmt::Result {
                formatter.write_str("an object")
            }

            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Ordered<T>, M::Error> {
                let mut entries = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    entries.push(entry);
                }
                Ok(Ordered(entries))
            }
        }

        deserializer.deserialize_map(OrderedVisitor(PhantomData))
    }
}

impl<T> Ordered<T> {
    fn unique(&self) -> Result<BTreeMap<&str, &T>, String> {
        let mut unique = BTreeMap::new();
        for (name, value) in &self.0 {
            if unique.insert(name.as_str(), value).is_some() {
                return Err(format!("`{name}` must not be repeated"));
            }
        }
        Ok(unique)
    }
}

/// Value of one property of an entry.
#[derive(Deserialize)]
#[serde(untagged)]
enum Property {
    Text(String),
    ByCause(Ordered<Property>),
    Other(IgnoredAny),
}

pub(crate) fn check(english: &str, indonesian: &str) -> Result<Names, String> {
    let mut names = Names::default();
    let english = check_file("en.json", english, &mut names)?;
    let indonesian = check_file("id.json", indonesian, &mut names)?;
    for (file, has, lacks) in [
        ("id.json", &english, &indonesian),
        ("en.json", &indonesian, &english),
    ] {
        if let Some(key) = has.keys().find(|key| !lacks.contains_key(*key)) {
            return Err(format!(
                "{file}: key `{key}`: every key must exist in every language"
            ));
        }
    }
    for (key, (kind, texts)) in &english {
        let Some((other_kind, other_texts)) = indonesian.get(key) else {
            continue;
        };
        let fail = |rule: String| Err(format!("id.json: key `{key}`: {rule}"));
        if kind != other_kind {
            return fail("`kind` must be the same as in en.json".to_owned());
        }
        if let Some(part) = texts
            .keys()
            .chain(other_texts.keys())
            .find(|part| !texts.contains_key(*part) || !other_texts.contains_key(*part))
        {
            return fail(format!(
                "cause names in `context` must be the same as in en.json (`{part}`)"
            ));
        }
        if let Some((part, _)) = texts
            .iter()
            .find(|(part, holes)| other_texts.get(*part) != Some(holes))
        {
            return fail(format!(
                "placeholders of `{part}` must be the same as in en.json"
            ));
        }
    }
    Ok(names)
}

fn check_file(
    file: &str,
    json: &str,
    names: &mut Names,
) -> Result<BTreeMap<String, (Kind, Placeholders)>, String> {
    let Ordered(entries): Ordered<Ordered<Property>> =
        serde_json::from_str(json).map_err(|error| format!("{file}: {error}"))?;
    let mut checked = BTreeMap::new();
    let mut previous = "";
    for (key, value) in &entries {
        let fail = |rule: String| format!("{file}: key `{key}`: {rule}");
        if !is_name(key) {
            return Err(fail("a key is lowercase words joined with `-`".to_owned()));
        }
        if key.as_str() <= previous {
            return Err(fail("keys must be sorted alphabetically".to_owned()));
        }
        previous = key;
        let entry = check_entry(value, &mut names.causes).map_err(fail)?;
        names.keys.insert(key.clone());
        checked.insert(key.clone(), entry);
    }
    Ok(checked)
}

fn check_entry(
    entry: &Ordered<Property>,
    causes: &mut BTreeSet<String>,
) -> Result<(Kind, Placeholders), String> {
    let entry = entry.unique()?;
    let kind = match entry.get("kind") {
        Some(Property::Text(kind)) => Kind::deserialize(kind.as_str().into_deserializer())
            .map_err(|error: ValueError| format!("`kind`: {error}"))?,
        Some(_) => return Err("`kind` must be a text".to_owned()),
        None => return Err("`kind` is required".to_owned()),
    };
    let properties: &[&str] = match kind {
        Kind::Violation | Kind::Label => &["text"],
        Kind::NeedsHuman => &["question", "context"],
        _ => &["cause", "action"],
    };
    if let Some(name) = entry
        .keys()
        .find(|name| **name != "kind" && !properties.contains(*name))
    {
        return Err(format!("property `{name}` is not allowed for this `kind`"));
    }
    let mut texts = Placeholders::new();
    for &name in properties {
        let value = entry
            .get(name)
            .ok_or_else(|| format!("property `{name}` is required for this `kind`"))?;
        match value {
            Property::ByCause(by_cause) if name == "context" && !by_cause.0.is_empty() => {
                for (cause, text) in by_cause.unique()? {
                    if !is_name(cause) {
                        return Err(format!("`{cause}` is not a valid cause name"));
                    }
                    causes.insert(cause.to_owned());
                    add_text(&mut texts, format!("{name}.{cause}"), text)?;
                }
            }
            _ => add_text(&mut texts, name.to_owned(), value)?,
        }
    }
    Ok((kind, texts))
}

fn add_text(texts: &mut Placeholders, part: String, value: &Property) -> Result<(), String> {
    let Property::Text(text) = value else {
        return Err(format!("`{part}` must be a text"));
    };
    let holes = segments(text)?
        .into_iter()
        .filter_map(|(_, name)| name.map(str::to_owned))
        .collect();
    texts.insert(part, holes);
    Ok(())
}

/// Keys and cause names become Rust constants, so their shape is restricted.
fn is_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.split('-').all(|word| {
            !word.is_empty()
                && word
                    .chars()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        })
}

pub(crate) fn constants(type_name: &str, names: &BTreeSet<String>) -> String {
    names
        .iter()
        .map(|name| {
            let constant = name.to_ascii_uppercase().replace('-', "_");
            format!(
                "#[doc = \"`{name}`\"]\npub const {constant}: {type_name} = {type_name}(\"{name}\");\n"
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{check, constants};

    fn sample() -> Value {
        json!({
            "file-missing": {"kind": "violation", "text": "{file} is missing"},
            "needs-human-agent-question": {
                "kind": "needs-human", "question": "{agent}?", "context": "{task}"
            },
            "needs-human-handover-uncertain": {
                "kind": "needs-human",
                "question": "How?",
                "context": {"not-configured": "a", "step-problem": "{step}"}
            },
            "open-board": {"kind": "label", "text": "Open {{board}}"},
            "task-exists": {"kind": "error", "cause": "{task} exists", "action": "Stop"}
        })
    }

    /// Checks the sample against a copy of it that `edit` changed, as `id.json`.
    fn check_with(edit: impl FnOnce(&mut Value)) -> Result<(), String> {
        let mut indonesian = sample();
        edit(&mut indonesian);
        check(&sample().to_string(), &indonesian.to_string()).map(|_| ())
    }

    /// Checks a catalog that `edit` changed in both languages.
    fn check_both(edit: impl FnOnce(&mut Value)) -> Result<(), String> {
        let mut catalog = sample();
        edit(&mut catalog);
        check(&catalog.to_string(), &catalog.to_string()).map(|_| ())
    }

    fn remove(catalog: &mut Value, key: &str, property: &str) {
        if let Some(entry) = catalog[key].as_object_mut() {
            entry.remove(property);
        }
    }

    fn assert_fails(result: Result<(), String>, parts: &[&str]) {
        let message = result.err().unwrap_or_default();
        for part in parts {
            assert!(message.contains(part), "`{part}` not in `{message}`");
        }
    }

    // req: FR-TEC-008 AC 8, FR-TEC-008 AC 9
    #[test]
    fn accepts_text_only_entries_and_both_context_shapes() {
        assert_eq!(check_both(|_| {}), Ok(()));
    }

    // req: FR-TEC-008 AC 1, FR-ARC-011 AC 1
    #[test]
    fn rejects_a_key_missing_from_one_language() {
        let result = check_with(|id| {
            if let Some(entries) = id.as_object_mut() {
                entries.remove("task-exists");
            }
        });
        assert_fails(result, &["id.json", "`task-exists`", "every language"]);
    }

    // req: FR-TEC-008 AC 3
    #[test]
    fn rejects_different_placeholders() {
        let result = check_with(|id| id["task-exists"]["cause"] = json!("{tugas} exists"));
        assert_fails(result, &["`task-exists`", "placeholders of `cause`"]);
        let result = check_with(|id| {
            id["needs-human-handover-uncertain"]["context"]["step-problem"] = json!("x");
        });
        assert_fails(result, &["placeholders of `context.step-problem`"]);
    }

    // req: FR-TEC-008 AC 4
    #[test]
    fn rejects_a_shape_that_does_not_fit_the_kind() {
        let result = check_both(|c| remove(c, "task-exists", "action"));
        assert_fails(result, &["`task-exists`", "`action` is required"]);
        for key in ["open-board", "file-missing"] {
            let result = check_both(|c| c[key]["action"] = json!("x"));
            assert_fails(result, &[key, "`action` is not allowed"]);
        }
        let result = check_both(|c| c["task-exists"]["note"] = json!("x"));
        assert_fails(result, &["`task-exists`", "`note` is not allowed"]);
    }

    // req: FR-TEC-008 AC 6
    #[test]
    fn rejects_a_kind_outside_the_table_or_different_per_language() {
        let result = check_both(|c| c["task-exists"]["kind"] = json!("fatal"));
        assert_fails(result, &["`task-exists`", "`kind`", "fatal"]);
        let result = check_with(|id| id["task-exists"]["kind"] = json!("warning"));
        assert_fails(result, &["`task-exists`", "`kind` must be the same"]);
    }

    // req: FR-TEC-008 AC 9
    #[test]
    fn rejects_wrong_needs_human_entries() {
        let key = "needs-human-agent-question";
        let result = check_both(|c| remove(c, key, "question"));
        assert_fails(result, &[key, "`question` is required"]);
        let result = check_both(|c| c[key]["action"] = json!("x"));
        assert_fails(result, &[key, "`action` is not allowed"]);
        let result = check_with(|id| {
            id["needs-human-handover-uncertain"]["context"] =
                json!({"not-configured": "a", "tool-problem": "{step}"});
        });
        assert_fails(
            result,
            &[
                "needs-human-handover-uncertain",
                "cause names",
                "step-problem",
            ],
        );
    }

    #[test]
    fn rejects_unsorted_keys_and_broken_braces() {
        let entry = r#"{"kind": "label", "text": "x"}"#;
        let unsorted = format!(r#"{{"b": {entry}, "a": {entry}}}"#);
        assert_fails(
            check(&unsorted, &unsorted).map(|_| ()),
            &["en.json", "`a`", "sorted"],
        );
        for text in ["{", "a}", "{}", "{a b}"] {
            let result = check_both(|c| c["open-board"]["text"] = json!(text));
            assert_fails(result, &["`open-board`", "brace"]);
        }
    }

    #[test]
    fn rejects_repeated_names_and_a_byte_order_mark() {
        let text = r#""kind": "error", "cause": "a", "action": "b""#;
        let context = r#""kind": "needs-human", "question": "q", "context": {"x": "a", "x": "b"}"#;
        for (catalog, name) in [
            (format!(r#"{{"a": {{{text}, "kind": "error"}}}}"#), "`kind`"),
            (format!(r#"{{"a": {{{text}, "cause": "c"}}}}"#), "`cause`"),
            (format!(r#"{{"a": {{{context}}}}}"#), "`x`"),
        ] {
            let result = check(&catalog, &catalog).map(|_| ());
            assert_fails(result, &["en.json", "`a`", name, "repeated"]);
        }
        let twice = format!(r#"{{"a": {{{text}}}, "a": {{{text}}}}}"#);
        assert_fails(check(&twice, &twice).map(|_| ()), &["`a`", "sorted"]);
        let marked = format!("\u{FEFF}{}", sample());
        assert_fails(check(&marked, &marked).map(|_| ()), &["en.json"]);
    }

    #[test]
    fn generates_one_constant_per_name() {
        let names = check(&sample().to_string(), &sample().to_string()).unwrap_or_default();
        assert!(
            constants("Cause", &names.causes)
                .contains(r#"pub const STEP_PROBLEM: Cause = Cause("step-problem");"#)
        );
        assert_eq!(names.keys.len(), 5);
    }
}
