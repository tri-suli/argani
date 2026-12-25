//! Allowed languages and scripts, and the term "task".

use super::repository::{Report, Repository};

const PYTHON_FIXTURE_FOLDERS: [&str; 3] = [
    "sample-projects/",
    "src/tests/server/fixtures/",
    "src/tests/web/fixtures/",
];
const LAUNCHER: &str = "src/launcher/argani.sh";
const LOCK_FILES: [&str; 2] = ["src/Cargo.lock", "src/package-lock.json"];

/// The interpreter line of a script. `#![` is a Rust attribute, not a shebang.
pub fn interpreter(text: &str) -> Option<&str> {
    let line = text.lines().next()?.strip_prefix("#!")?;
    (!line.starts_with('[')).then(|| line.trim())
}

pub fn check(repository: &Repository, report: &mut Report) {
    for path in &repository.files {
        let in_fixtures = PYTHON_FIXTURE_FOLDERS
            .iter()
            .any(|folder| path.starts_with(folder));
        if path.ends_with(".py") && !in_fixtures {
            report.add(path, format!("structure: '{path}' is Python source; Python is not allowed in this repository; rewrite it in Rust as an xtask command or move it into a fixture folder"));
        }
        let text = repository.text(path);
        let shebang = text.as_deref().and_then(interpreter);
        let is_sh = shebang.is_some_and(|line| line.split_whitespace().next() == Some("/bin/sh"));
        if let Some(line) = shebang
            && !is_sh
        {
            report.add(path, format!("structure: '{path}' uses the interpreter '{line}'; only '#!/bin/sh' is allowed; remove the shebang line, or rewrite the script as an xtask command"));
        }
        if (path.ends_with(".sh") || is_sh) && path != LAUNCHER {
            report.add(path, format!("structure: '{path}' is a shell script other than {LAUNCHER}; remove it, or rewrite it as an xtask command"));
        }
        terms(path, text.as_deref(), report);
    }
}

fn terms(path: &str, text: Option<&str>, report: &mut Report) {
    // The check itself, third-party workflow syntax, and third-party package names are exempt.
    let exempt = path.starts_with("src/xtask/")
        || LOCK_FILES.contains(&path)
        || (path.starts_with(".github/workflows/")
            && (path.ends_with(".yml") || path.ends_with(".yaml")));
    if exempt {
        return;
    }
    let message = |line: usize| format!("terms: '{path}:{line}' uses the term 'job'; use 'task'");
    if has_forbidden_term(path) {
        report.add(
            path,
            format!("terms: '{path}' uses the term 'job'; use 'task'"),
        );
    }
    for (index, line) in text.unwrap_or_default().lines().enumerate() {
        if has_forbidden_term(&without_third_party_syntax(line)) {
            report.add_at(path, index + 1, message(index + 1));
        }
    }
}

/// Removes URLs and the `--jobs` / `-j` flags of third-party tools together with their values.
fn without_third_party_syntax(line: &str) -> String {
    let mut kept = Vec::new();
    let mut value_follows = false;
    for word in line.split_whitespace() {
        let bare = word.trim_matches(|c: char| "`'\"().,;:".contains(c));
        let flag = bare == "--jobs" || bare == "-j";
        let joined = bare.starts_with("--jobs=")
            || bare
                .strip_prefix("-j")
                .is_some_and(|n| n.starts_with(|c: char| c.is_ascii_digit()));
        let number = value_follows && bare.chars().all(|c| c.is_ascii_digit());
        value_follows = flag;
        if !(flag || joined || number) {
            kept.push(without_urls(word));
        }
    }
    kept.join(" ")
}

/// The word without the addresses in it; the text around them is still checked.
fn without_urls(word: &str) -> String {
    let mut rest = word.to_owned();
    while let Some(separator) = rest.find("://") {
        let start = rest[..separator]
            .rfind(|c: char| !c.is_ascii_alphanumeric() && !"+-.".contains(c))
            .map_or(0, |before| {
                before + rest[before..].chars().next().map_or(1, char::len_utf8)
            });
        let end = rest[separator..]
            .find(|c: char| "\"'`()<>[]".contains(c))
            .map_or(rest.len(), |length| separator + length);
        rest.replace_range(start..end, " ");
    }
    rest
}

/// Splits identifiers at case changes and separators, and looks for the word itself.
fn has_forbidden_term(text: &str) -> bool {
    let mut words = vec![String::new()];
    let mut previous_lower = false;
    let mut characters = text.chars().peekable();
    while let Some(character) = characters.next() {
        let upper = character.is_ascii_uppercase();
        let new_word =
            upper && (previous_lower || characters.peek().is_some_and(char::is_ascii_lowercase));
        if new_word || !character.is_alphabetic() {
            words.push(String::new());
        }
        if character.is_alphabetic()
            && let Some(word) = words.last_mut()
        {
            word.push(character.to_ascii_lowercase());
        }
        previous_lower = character.is_ascii_lowercase();
    }
    words.iter().any(|word| word == "job" || word == "jobs")
}

#[cfg(test)]
mod tests;
