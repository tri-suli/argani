//! Collects the violations and judges the forms that many keys share.

use argani_messages::{Key, key};
use serde_json::{Map, Value};

use crate::home::violation::Violation;

#[derive(Default)]
pub(super) struct Checker {
    pub violations: Vec<Violation>,
}

impl Checker {
    pub fn report(&mut self, at: &str, problem: Key) {
        self.violations.push(Violation::new(at, problem));
    }

    pub fn report_value(
        &mut self,
        at: &str,
        problem: Key,
        name: &'static str,
        value: impl ToString,
    ) {
        self.violations
            .push(Violation::new(at, problem).with(name, value));
    }

    pub fn bad_pattern(&mut self, at: &str, pattern: &str) {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_BAD_PATTERN;
        self.report_value(at, problem, "pattern", pattern);
    }

    pub fn reserved(&mut self, at: &str, value: &str) {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_RESERVED_NAME;
        self.report_value(at, problem, "value", value);
    }

    pub fn not_allowed_here(&mut self, at: &str, value: &str) {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_NOT_ALLOWED_HERE;
        self.report_value(at, problem, "value", value);
    }

    pub fn empty(&mut self, at: &str) {
        self.report(at, key::PROJECT_CONFIG_INVALID_PROBLEM_EMPTY);
    }

    fn wrong_type(&mut self, at: &str, expected: &str) {
        let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_WRONG_TYPE;
        self.report_value(at, problem, "expected", expected);
    }

    fn typed<'a, T: ?Sized>(
        &mut self,
        at: &str,
        value: Option<&'a T>,
        expected: &str,
    ) -> Option<&'a T> {
        if value.is_none() {
            self.wrong_type(at, expected);
        }
        value
    }

    pub fn string<'a>(&mut self, at: &str, value: &'a Value) -> Option<&'a str> {
        self.typed(at, value.as_str(), "text")
    }

    pub fn list<'a>(&mut self, at: &str, value: &'a Value) -> Option<&'a Vec<Value>> {
        self.typed(at, value.as_array(), "list")
    }

    pub fn object<'a>(&mut self, at: &str, value: &'a Value) -> Option<&'a Map<String, Value>> {
        self.typed(at, value.as_object(), "object")
    }

    pub fn boolean(&mut self, at: &str, value: &Value) {
        self.typed(at, value.as_bool().as_ref(), "boolean");
    }

    /// A text that is not blank.
    pub fn text<'a>(&mut self, at: &str, value: &'a Value) -> Option<&'a str> {
        let text = self.string(at, value)?;
        if text.trim().is_empty() {
            self.empty(at);
            return None;
        }
        Some(text)
    }

    /// A text that is not blank and has one line.
    pub fn line<'a>(&mut self, at: &str, value: &'a Value) -> Option<&'a str> {
        let text = self.text(at, value)?;
        if text.contains(['\n', '\r']) {
            self.report(at, key::PROJECT_CONFIG_INVALID_PROBLEM_MULTILINE);
            return None;
        }
        Some(text)
    }

    /// A list of texts, none of them blank.
    pub fn texts<'a>(&mut self, at: &str, value: &'a Value) -> Vec<&'a str> {
        let Some(list) = self.list(at, value) else {
            return Vec::new();
        };
        list.iter()
            .enumerate()
            .filter_map(|(index, item)| self.text(&format!("{at}.{index}"), item))
            .collect()
    }

    pub fn one_of(&mut self, at: &str, value: &str, allowed: &[&str]) -> bool {
        let found = allowed.contains(&value);
        if !found {
            let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_NOT_ALLOWED_VALUE;
            self.violations.push(
                Violation::new(at, problem)
                    .with("value", value)
                    .with("allowed", allowed.join(", ")),
            );
        }
        found
    }

    pub fn unique(&mut self, at: &str, values: &[&str]) {
        for (index, value) in values.iter().enumerate() {
            if values[..index].contains(value) {
                let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_DUPLICATE_VALUE;
                self.report_value(at, problem, "value", value);
            }
        }
    }

    pub fn required<'a>(
        &mut self,
        at: &str,
        map: &'a Map<String, Value>,
        field: &str,
    ) -> Option<&'a Value> {
        let value = map.get(field);
        if value.is_none() {
            let problem = key::PROJECT_CONFIG_INVALID_PROBLEM_MISSING_KEY;
            self.report(&joined(at, field), problem);
        }
        value
    }

    /// Reports every key of `map` that is not in `known`, with the most similar one.
    pub fn known_keys(&mut self, at: &str, map: &Map<String, Value>, known: &[&'static str]) {
        for name in map.keys().filter(|name| !known.contains(&name.as_str())) {
            let mut violation = Violation::new(
                joined(at, name),
                key::PROJECT_CONFIG_INVALID_PROBLEM_UNKNOWN_KEY,
            );
            violation.suggestion = known
                .iter()
                .copied()
                .min_by_key(|candidate| distance(name, candidate));
            self.violations.push(violation);
        }
    }
}

pub(super) fn joined(at: &str, field: &str) -> String {
    if at.is_empty() {
        field.to_owned()
    } else {
        format!("{at}.{field}")
    }
}

/// Levenshtein distance without regard to letter case.
fn distance(left: &str, right: &str) -> usize {
    let right: Vec<char> = right.to_lowercase().chars().collect();
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (i, l) in left.to_lowercase().chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, r) in right.iter().enumerate() {
            let cost = (diagonal + usize::from(l != *r))
                .min(row[j] + 1)
                .min(row[j + 1] + 1);
            diagonal = row[j + 1];
            row[j + 1] = cost;
        }
    }
    row[right.len()]
}
