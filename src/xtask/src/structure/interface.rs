//! File layout of the interface layer of the `argani` crate: subcommands, hook events, and the office router.

use std::collections::{BTreeMap, BTreeSet};

use super::repository::{Report, Repository};
use super::source::{PathUse, paths, production_tokens};
use super::tokens::{Kind, Token, closing, follows};

const APP: &str = "src/app/app.rs";
const COMMANDS: &str = "src/app/cli/commands/";
const EVENTS: &str = "src/app/hook/events/";
const CONTROLLERS: &str = "src/app/office/controllers/";
const MIDDLEWARE: &str = "src/app/office/middleware/";
const ROUTES: &str = "src/app/office/routes.rs";
/// Access to files, the index, and snapshots belongs to argani-core.
const CORE_ONLY: [&[&str]; 4] = [&["std", "fs"], &["rusqlite"], &["ignore"], &["similar"]];
/// Subcommands that have no file: hooks are registered as events, help is served by clap.
const WITHOUT_FILE: [&str; 2] = ["hook", "help"];

pub fn check(repository: &Repository, report: &mut Report) {
    subcommands(repository, report);
    registrations(repository, report);
    routes(repository, report);
    core_only(repository, report);
}

fn tokens_of(repository: &Repository, path: &str) -> Vec<Token> {
    production_tokens(&repository.text(path).unwrap_or_default())
}

/// Files of a convention folder; `mod.rs` files only support them.
fn members<'a>(repository: &'a Repository, folder: &'a str) -> impl Iterator<Item = &'a str> {
    repository
        .files_in(folder, ".rs")
        .filter(|path| !path.ends_with("/mod.rs"))
}

struct Variant {
    name: String,
    /// Type that may hold the actions of this group.
    inner: Option<String>,
}

/// What the clap derive declarations say about subcommands.
#[derive(Default)]
struct Definitions {
    enums: BTreeMap<String, Vec<Variant>>,
    /// Struct name to the enum of its `#[command(subcommand)]` field, and whether that field is optional.
    holders: BTreeMap<String, (String, bool)>,
    root: Option<String>,
}

fn kebab(name: &str) -> String {
    let mut result = String::new();
    for character in name.chars() {
        if character.is_ascii_uppercase() && !result.is_empty() {
            result.push('-');
        }
        result.push(character.to_ascii_lowercase());
    }
    result
}

/// The type of the `#[command(subcommand)]` field inside the braces at `open`, and whether it is optional.
fn subcommand_field(tokens: &[Token], open: usize) -> Option<(String, bool)> {
    let body = &tokens[open..closing(tokens, open)];
    let attribute =
        (0..body.len()).find(|i| follows(body, *i, &["command", "(", "subcommand", ")"]))?;
    let colon = attribute + body[attribute..].iter().position(|t| t.is(":"))?;
    let field_type: Vec<&Token> = body[colon + 1..]
        .iter()
        .take_while(|t| !t.is(",") && !t.is("}"))
        .filter(|t| t.kind == Kind::Word)
        .collect();
    let optional = field_type.iter().any(|t| t.is("Option"));
    Some((field_type.last()?.text.clone(), optional))
}

fn read_definitions(tokens: &[Token], definitions: &mut Definitions) {
    let mut derived: Vec<String> = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if follows(tokens, index, &["derive", "("]) {
            let end = closing(tokens, index + 1);
            derived = tokens[index + 2..end]
                .iter()
                .map(|t| t.text.clone())
                .collect();
            index = end;
        } else if tokens[index].is("enum") || tokens[index].is("struct") {
            let is_enum = tokens[index].is("enum");
            let name = tokens
                .get(index + 1)
                .map(|t| t.text.clone())
                .unwrap_or_default();
            let open = (index..tokens.len()).find(|i| tokens[*i].is("{") || tokens[*i].is(";"));
            if let Some(open) = open.filter(|i| tokens[*i].is("{")) {
                if is_enum && derived.iter().any(|d| d == "Subcommand") {
                    definitions.enums.insert(name, variants(tokens, open));
                } else if !is_enum && let Some(field) = subcommand_field(tokens, open) {
                    if derived.iter().any(|d| d == "Parser") {
                        definitions.root = Some(field.0.clone());
                    }
                    definitions.holders.insert(name, field);
                }
            }
            derived.clear();
        }
        index += 1;
    }
}

fn variants(tokens: &[Token], open: usize) -> Vec<Variant> {
    let end = closing(tokens, open);
    let mut variants = Vec::new();
    let mut explicit_name = None;
    let mut index = open + 1;
    while index < end {
        if follows(tokens, index, &["#", "["]) {
            let close = closing(tokens, index + 1);
            let attribute = &tokens[index + 2..close];
            explicit_name = (0..attribute.len())
                .find(|i| follows(attribute, *i, &["name", "="]))
                .and_then(|i| attribute.get(i + 2).map(|t| t.text.clone()))
                .or(explicit_name);
            index = close + 1;
            continue;
        }
        let name = explicit_name
            .take()
            .unwrap_or_else(|| kebab(&tokens[index].text));
        let mut inner = None;
        index += 1;
        if tokens.get(index).is_some_and(|t| t.is("(")) {
            let close = closing(tokens, index);
            inner = tokens[index + 1..close]
                .iter()
                .rfind(|t| t.kind == Kind::Word)
                .map(|t| t.text.clone());
            index = close + 1;
        } else if tokens.get(index).is_some_and(|t| t.is("{")) {
            // A group written inline: remember it under a type name that no real type can have.
            inner = subcommand_field(tokens, index)
                .map(|(name, optional)| format!("{}{name}", if optional { "?" } else { "" }));
            index = closing(tokens, index) + 1;
        }
        variants.push(Variant { name, inner });
        while index < end && !tokens[index].is(",") {
            index += 1;
        }
        index += 1;
    }
    variants
}

/// Adds the expected command file of every subcommand below `enumeration`.
fn expected_files(
    definitions: &Definitions,
    enumeration: &str,
    words: &[String],
    expected: &mut BTreeMap<String, String>,
) {
    for variant in definitions.enums.get(enumeration).into_iter().flatten() {
        if words.is_empty() && WITHOUT_FILE.contains(&variant.name.as_str()) {
            continue;
        }
        let mut words = words.to_vec();
        words.push(variant.name.clone());
        let group = variant.inner.as_deref().and_then(|inner| {
            let inline = inner.strip_prefix('?');
            let name = inline.unwrap_or(inner);
            match definitions.holders.get(name) {
                Some((nested, optional)) => Some((nested.as_str(), *optional)),
                None => definitions
                    .enums
                    .contains_key(name)
                    .then_some((name, inline.is_some())),
            }
        });
        let path: Vec<String> = words.iter().map(|word| word.replace('-', "_")).collect();
        let path = format!("{COMMANDS}{}", path.join("/"));
        match group {
            Some((nested, optional)) => {
                if optional {
                    expected.insert(format!("{path}/launch.rs"), words.join(" "));
                }
                expected_files(definitions, nested, &words, expected);
            }
            None => {
                expected.insert(format!("{path}.rs"), words.join(" "));
            }
        }
    }
}

fn subcommands(repository: &Repository, report: &mut Report) {
    let mut definitions = Definitions::default();
    for path in repository.files_in("src/app/", ".rs") {
        read_definitions(&tokens_of(repository, path), &mut definitions);
    }
    let mut expected = BTreeMap::new();
    if let Some(root) = &definitions.root {
        expected_files(&definitions, root, &[], &mut expected);
    }
    let files: BTreeSet<&str> = members(repository, COMMANDS).collect();
    for file in files.iter().filter(|file| !expected.contains_key(**file)) {
        report.add(file, format!("layout: '{file}' has no matching subcommand; remove the file or add the subcommand to the clap definition"));
    }
    for (path, subcommand) in &expected {
        if !files.contains(path.as_str()) {
            report.add(
                path,
                format!("layout: subcommand '{subcommand}' has no file; add '{path}'"),
            );
        }
    }
}

/// How often the code of `file` refers to the module `segments`.
fn references(used: &[PathUse], segments: &[&str]) -> usize {
    used.iter()
        .filter(|path| !path.imported)
        .filter(|path| {
            path.segments
                .windows(segments.len())
                .any(|window| window.iter().zip(segments).all(|(a, b)| a == b))
        })
        .count()
}

fn registrations(repository: &Repository, report: &mut Report) {
    let used = paths(&tokens_of(repository, APP));
    let commands = members(repository, COMMANDS).map(|path| (path, COMMANDS, "run"));
    let events = members(repository, EVENTS).map(|path| (path, EVENTS, "handle"));
    for (path, folder, function) in commands.chain(events) {
        let module = path[folder.len()..].trim_end_matches(".rs");
        let mut segments: Vec<&str> = module.split('/').collect();
        // A top-level command is told apart from an action of the same name by its folder.
        if segments.len() == 1 {
            segments.insert(
                0,
                if folder == COMMANDS {
                    "commands"
                } else {
                    "events"
                },
            );
        }
        segments.push(function);
        if references(&used, &segments) != 1 {
            report.add(path, format!("layout: '{path}' is not registered exactly once in {APP}; register it once in app.rs"));
        }
    }
}

fn routes(repository: &Repository, report: &mut Report) {
    let used = paths(&tokens_of(repository, ROUTES));
    for (folder, module) in [(CONTROLLERS, "controllers"), (MIDDLEWARE, "middleware")] {
        for path in members(repository, folder) {
            let name = path[folder.len()..].trim_end_matches(".rs");
            if references(&used, &[module, name]) != 1 {
                report.add(path, format!("layout: '{path}' is not referenced exactly once in {ROUTES}; register it once in routes.rs"));
            }
        }
    }
    for path in repository.files_in("src/app/office/", ".rs") {
        if path == ROUTES {
            continue;
        }
        for used in paths(&tokens_of(repository, path)) {
            if !used.imported && used.segments.ends_with(&["Router".into(), "new".into()]) {
                let line = used.line;
                report.add_at(path, line, format!("layout: '{path}:{line}' creates a Router outside {ROUTES}; move the Router::new call into routes.rs"));
            }
        }
    }
}

fn core_only(repository: &Repository, report: &mut Report) {
    for folder in [COMMANDS, EVENTS, CONTROLLERS] {
        for path in repository.files_in(folder, ".rs") {
            for used in paths(&tokens_of(repository, path)) {
                if let Some(prefix) = CORE_ONLY.iter().find(|prefix| used.starts_with(prefix)) {
                    let (line, what) = (used.line, prefix.join("::"));
                    report.add_at(path, line, format!("layout: '{path}:{line}' uses '{what}' in a command, hook event, or controller; call the argani-core module that owns file, index, and snapshot access"));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
