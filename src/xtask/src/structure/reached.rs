//! Every Rust file is compiled and every office test is run, so that no test is silently left out.

use std::collections::{BTreeMap, BTreeSet};

use super::docs::resolve;
use super::repository::{DATA_FOLDERS, Report, Repository};
use super::tokens::{Kind, Language, Token, closing, follows, lex};

const WEB_TESTS: &str = "src/tests/web/";
const WEB_SUITES: [&str; 3] = ["unit/", "integration/", "e2e/"];

pub fn check(repository: &Repository, report: &mut Report) {
    for (path, reason) in never_run(repository) {
        report.add(&path, format!("structure: '{path}' {reason}"));
    }
}

/// Files whose tests never run, each with the reason and the way out.
pub fn never_run(repository: &Repository) -> BTreeMap<String, &'static str> {
    let mut found = BTreeMap::new();
    let is_data = |path: &str| DATA_FOLDERS.iter().any(|folder| path.starts_with(folder));
    let mut waiting = crate_roots(repository);
    let mut reached: BTreeSet<String> = BTreeSet::new();
    while let Some(path) = waiting.pop() {
        if let Some(text) = repository.text(&path)
            && reached.insert(path.clone())
        {
            waiting.extend(modules(&path, &lex(&text, Language::Rust)));
        }
    }
    for path in repository.files_in("src/", ".rs") {
        if !is_data(path) && !reached.contains(path) {
            found.insert(path.to_owned(), "is not part of any crate, so its tests never run; declare it with 'mod' or remove it");
        }
    }
    for path in repository.files_in(WEB_TESTS, ".ts") {
        let in_suite = WEB_SUITES
            .iter()
            .any(|suite| path[WEB_TESTS.len()..].starts_with(suite));
        if is_data(path) || in_suite && path.ends_with(".test.ts") {
            continue;
        }
        let tokens = lex(
            &repository.text(path).unwrap_or_default(),
            Language::TypeScript,
        );
        let holds_test = (0..tokens.len()).any(|index| {
            let member = index > 0 && tokens[index - 1].is(".");
            let named = ["test", "it", "describe"]
                .iter()
                .any(|name| tokens[index].is(name));
            let titled = follows(&tokens, index + 1, &["("])
                && tokens.get(index + 2).is_some_and(|t| t.kind == Kind::Text);
            // `test.extend(...)` makes a helper; `test.only`, `test.each`, and the like are tests.
            let modified = follows(&tokens, index + 1, &["."])
                && tokens.get(index + 2).is_some_and(|t| !t.is("extend"));
            named && !member && (titled || modified)
        });
        if holds_test {
            found.insert(
                path.to_owned(),
                "holds a test that never runs; put it in a '.test.ts' file in unit/, integration/, or e2e/ of src/tests/web/",
            );
        }
    }
    found
}

/// The files that Cargo compiles first: conventional names and the paths of declared targets.
fn crate_roots(repository: &Repository) -> Vec<String> {
    let mut roots = Vec::new();
    for manifest in repository.files_in("src/", "Cargo.toml") {
        let conventional = ["build.rs", "src/lib.rs", "src/main.rs"].map(str::to_owned);
        let table: toml::Table = repository
            .text(manifest)
            .and_then(|text| toml::from_str(&text).ok())
            .unwrap_or_default();
        let declared = ["lib", "bin", "test", "bench", "example"]
            .iter()
            .filter_map(|kind| table.get(*kind))
            .flat_map(|value| match value.as_array() {
                Some(targets) => targets.iter().collect(),
                None => vec![value],
            })
            .filter_map(|target| target.get("path")?.as_str().map(str::to_owned));
        roots.extend(
            conventional
                .into_iter()
                .chain(declared)
                .map(|path| resolve(manifest, &path)),
        );
    }
    roots
}

/// The files that the `mod name;` declarations of a file may load.
// shortcut: a `path` attribute inside an inline module is resolved as if outside; extend when one appears.
fn modules(path: &str, tokens: &[Token]) -> Vec<String> {
    let (folder, file) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = file.trim_end_matches(".rs");
    // Only the files that own their folder load modules from beside them. The entry point of a test
    // target or a fuzz target has any name, so both places are tried.
    let folders = [folder.to_owned(), format!("{folder}/{stem}")];
    let owns_folder = ["main", "lib", "mod", "build"].contains(&stem);
    let is_entry_point = path.starts_with("src/tests/server/");
    let folders = match (owns_folder, is_entry_point) {
        (true, _) => &folders[..1],
        (false, true) => &folders[..],
        (false, false) => &folders[1..],
    };
    let mut found = Vec::new();
    let mut attributes: Vec<&Token> = Vec::new();
    // The open braces, each with the folder part that an inline module adds.
    let mut open: Vec<String> = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if follows(tokens, index, &["#", "["]) {
            let end = closing(tokens, index + 1);
            attributes.extend(&tokens[index..end]);
            index = end + 1;
            continue;
        }
        let name = tokens.get(index + 1);
        if tokens[index].is("mod")
            && tokens.get(index + 2).is_some_and(|t| t.is(";"))
            && let Some(name) = name
        {
            let inline = open.concat();
            for folder in folders {
                let folder = format!("{folder}{inline}");
                found.push(format!("{folder}/{}.rs", name.text));
                found.push(format!("{folder}/{}/mod.rs", name.text));
            }
            let named = attributes
                .windows(3)
                .filter(|part| part[0].is("path") && part[1].is("=") && part[2].kind == Kind::Text);
            found.extend(named.map(|part| resolve(path, &part[2].text)));
        }
        if tokens[index].is("{") {
            let is_module = index > 1 && tokens[index - 2].is("mod");
            open.push(if is_module {
                format!("/{}", tokens[index - 1].text)
            } else {
                String::new()
            });
        } else if tokens[index].is("}") {
            open.pop();
        }
        // Attributes belong to the next item; a visibility may stand between them.
        if tokens[index].is(";") || tokens[index].is("{") || tokens[index].is("}") {
            attributes.clear();
        }
        index += 1;
    }
    found
}

#[cfg(test)]
mod tests;
