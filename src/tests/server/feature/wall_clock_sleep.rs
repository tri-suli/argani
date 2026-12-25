//! Tests move the fake clock instead of waiting for real time (FR-QAS-010).

mod common;

use common::directory::{Content, snapshot};

/// Tests that wait for another real process may use the real clock (FR-QAS-010, edge cases).
const EXCEPTIONS: [&str; 1] = ["tests/server/feature/lock_contract.rs"];

/// Split so that this file does not find itself.
const THREAD: &str = "thread";

/// Whether the code waits for real time.
fn sleeps(code: &str) -> bool {
    let sleep = concat!("sle", "ep");
    code.contains(&format!("{THREAD}::{sleep}"))
        || code.contains(concat!("park_", "timeout"))
        // A list of imports, as in `use std::..::{self, ..}`.
        || code.split(&format!("{THREAD}::{}", '{')).skip(1).any(|list| {
            let list = list.split('}').next().unwrap_or(list);
            list.split(|letter: char| !letter.is_alphanumeric() && letter != '_')
                .any(|name| name == sleep)
        })
}

/// The part of a Rust file that is test code.
fn test_code<'a>(path: &str, text: &'a str) -> Option<&'a str> {
    if path.starts_with("tests/") || path.ends_with("/tests.rs") {
        return Some(text);
    }
    // In product files only the unit tests at the end count.
    text.split_once("#[cfg(test)]").map(|(_, tests)| tests)
}

// req: FR-QAS-010 AC 2
#[test]
fn no_test_sleeps_on_the_real_clock() {
    let source = common::repository().join("src");
    let mut found = Vec::new();
    for folder in ["app", "crates", "tests/server"] {
        for (path, entry) in snapshot(&source.join(folder)) {
            let path = format!("{folder}/{}", path.display());
            let Content::File(bytes) = entry.content else {
                continue;
            };
            if !path.ends_with(".rs") || EXCEPTIONS.contains(&path.as_str()) {
                continue;
            }
            let text = String::from_utf8(bytes).unwrap();
            if test_code(&path, &text).is_some_and(sleeps) {
                found.push(path);
            }
        }
    }
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn every_way_to_wait_is_found_in_test_code() {
    let sleep = concat!("sle", "ep");
    for code in [
        format!("std::{THREAD}::{sleep}(time);"),
        format!("use std::{THREAD}::{}self, {sleep}{};", '{', '}'),
        format!("use std::{THREAD}::{}\n    {sleep},\n{};", '{', '}'),
        format!("{THREAD}::{}(time);", concat!("park_", "timeout")),
    ] {
        assert!(sleeps(&code), "{code}");
    }
    let harmless = format!(
        "use std::{THREAD}::{}self, spawn{};\nclock::sleeper();",
        '{', '}'
    );
    assert!(!sleeps(&harmless));
    assert_eq!(test_code("crates/a/src/tests.rs", "body"), Some("body"));
    assert_eq!(test_code("crates/a/src/lib.rs", "body"), None);
}
