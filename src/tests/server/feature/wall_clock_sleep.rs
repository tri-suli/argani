//! Tests move the fake clock instead of waiting for real time (FR-QAS-010).
//!
//! The scan reads names, so it does not see: a loop that waits for an `Instant` to pass, a
//! `sleep` inside the text of a shell command, or a wait hidden behind another name or a macro.

mod common;

use common::directory::{Content, snapshot};

/// Tests that wait for another real process may use the real clock (FR-QAS-010, edge cases).
const EXCEPTIONS: [&str; 1] = ["tests/server/feature/lock_contract.rs"];

/// Split so that this file does not find itself.
const THREAD: &str = "thread";

/// Whether the code waits for real time.
fn sleeps(code: &str) -> bool {
    let sleep = concat!("sle", "ep");
    let program = |path: &str| {
        [format!("new(\"{path}"), format!("command(\"{path}")]
            .iter()
            .any(|call| code.contains(&format!("{call}{sleep}\"")))
    };
    // `thread` under another name, as in `use std::.. as pause`.
    let renamed = code.split(&format!("{THREAD} as ")).skip(1).any(|rest| {
        let name = rest.split(|letter: char| !letter.is_alphanumeric() && letter != '_');
        let name = name.into_iter().next().unwrap_or_default();
        code.contains(&format!("{name}::{sleep}"))
    });
    renamed
        || code.contains(&format!("{THREAD}::{sleep}"))
        || code.contains(concat!("park_", "timeout"))
        || ["", "/bin/", "/usr/bin/"].into_iter().any(program)
        // A list of imports, as in `use std::..::{self, ..}`.
        || code.split(&format!("{THREAD}::{}", '{')).skip(1).any(|list| {
            let list = list.split('}').next().unwrap_or(list);
            list.split(|letter: char| !letter.is_alphanumeric() && letter != '_')
                .any(|name| name == sleep)
        })
}

/// Whether a web test waits for real time.
fn web_test_sleeps(code: &str) -> bool {
    let timer = concat!("set", "Timeout");
    // `test.set..` is the time limit of a Playwright test.
    let code = code.replace(&format!("test.{timer}("), "");
    code.contains(concat!("waitFor", "Timeout")) || code.contains(timer)
}

/// The part of a Rust file that is test code.
fn test_code<'a>(path: &str, text: &'a str) -> Option<&'a str> {
    let name = path.rsplit('/').next().unwrap_or(path);
    if path.starts_with("tests/") || name == "tests.rs" || name.starts_with("test_") {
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
    for folder in ["app", "crates", "xtask/src", "tests/server", "tests/web"] {
        for (path, entry) in snapshot(&source.join(folder)) {
            let path = format!("{folder}/{}", path.display());
            let Content::File(bytes) = entry.content else {
                continue;
            };
            if EXCEPTIONS.contains(&path.as_str()) {
                continue;
            }
            let waits = if path.ends_with(".rs") {
                let text = String::from_utf8(bytes).unwrap();
                test_code(&path, &text).is_some_and(sleeps)
            } else {
                path.ends_with(".ts") && web_test_sleeps(&String::from_utf8(bytes).unwrap())
            };
            if waits {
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
        format!("use std::{THREAD} as pause;\npause::{sleep}(time);"),
        format!(
            "use std::{}{THREAD} as pause{};\npause::{sleep}(time);",
            '{', '}'
        ),
        format!("Command::new(\"{sleep}\").arg(\"1\")"),
        format!("Command::new(\"/bin/{sleep}\")"),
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
    assert_eq!(
        test_code("xtask/src/test_repository.rs", "body"),
        Some("body")
    );
    for code in [
        concat!("await page.waitFor", "Timeout(100);"),
        concat!("set", "Timeout(done, 100);"),
    ] {
        assert!(web_test_sleeps(code), "{code}");
    }
    assert!(!web_test_sleeps(concat!("test.set", "Timeout(60_000);")));
}
