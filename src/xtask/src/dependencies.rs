//! The `dependencies` stage: the list of allowed dependencies, the graph of the binary, the npm
//! licenses and sources, the advisory exceptions, `cargo deny`, and `npm audit`.

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use crate::process::Toolbox;

const ALLOWED: &str = include_str!("../data/allowed-dependencies.toml");
/// Also the home of the license list that the npm packages have to meet.
const DENY: &str = include_str!("../../deny.toml");
const LIST: &str = "src/xtask/data/allowed-dependencies.toml";
const FUZZ_MANIFEST: &str = "tests/server/fuzz/Cargo.toml";
const LIBRARIES: [&str; 3] = ["argani-core", "argani-messages", "argani-platform"];
/// The library crates stay free of the async server.
const SERVER_CRATES: [&str; 3] = ["axum", "hyper", "tokio"];
const REGISTRY: &str = "https://registry.npmjs.org/";
const LONGEST_EXCEPTION_DAYS: i64 = 90;

pub fn check(root: &Path, tools: &mut dyn Toolbox, say: &mut impl FnMut(String)) -> bool {
    check_against(root, DENY, tools, say)
}

fn check_against(
    root: &Path,
    deny_text: &str,
    tools: &mut dyn Toolbox,
    say: &mut impl FnMut(String),
) -> bool {
    let source = root.join("src");
    let fuzz = source.join(FUZZ_MANIFEST).exists();
    let mut violations = direct_crates(&source, fuzz, tools);
    violations.extend(graph(&source, tools));
    violations.extend(npm(&source));
    violations.extend(exceptions(deny_text, today()));
    let mut passed = violations.is_empty();
    violations.into_iter().for_each(&mut *say);

    let deny = ["cargo", "deny", "--config", "deny.toml", "--locked"];
    let mut workspace = deny.to_vec();
    workspace.extend(["--workspace", "check"]);
    passed &= tools.run(&source, &workspace);
    if fuzz {
        let mut separate = deny.to_vec();
        separate.extend(["--manifest-path", FUZZ_MANIFEST, "check"]);
        passed &= tools.run(&source, &separate);
    }
    // Every option that the environment or a configuration file could use to empty the audit.
    let audit = [
        "npm",
        "audit",
        "--package-lock-only",
        "--include=dev",
        "--include=optional",
        "--include=peer",
        "--offline=false",
        "--audit-level=low",
    ];
    passed &= tools.run(&source, &audit);
    passed
}

fn allowed_list<'a>(table: &'a toml::Table, section: &str, key: &str) -> BTreeSet<&'a str> {
    names(table.get(section).and_then(|section| section.get(key)))
}

fn names(value: Option<&toml::Value>) -> BTreeSet<&str> {
    let list = value.and_then(toml::Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .collect()
}

fn metadata(source: &Path, arguments: &[&str], tools: &mut dyn Toolbox) -> Option<Value> {
    let mut command = vec!["cargo", "metadata", "--format-version", "1"];
    command.extend(arguments);
    serde_json::from_str(&tools.capture(source, &command)?).ok()
}

fn unreadable(manifest: &str) -> String {
    format!(
        "dependencies: '{manifest}' cannot be loaded by 'cargo metadata'; run it and fix the error it prints"
    )
}

/// Every direct dependency of every manifest has to be in the list.
fn direct_crates(source: &Path, fuzz: bool, tools: &mut dyn Toolbox) -> Vec<String> {
    let allowed: toml::Table = toml::from_str(ALLOWED).unwrap_or_default();
    let runtime = allowed_list(&allowed, "crates", "runtime");
    let development = allowed_list(&allowed, "crates", "development");
    let mut violations = Vec::new();
    let mut members = BTreeSet::new();
    let mut manifests = vec!["Cargo.toml"];
    manifests.extend(fuzz.then_some(FUZZ_MANIFEST));
    for manifest in manifests {
        let arguments = ["--no-deps", "--manifest-path", manifest];
        // Metadata that does not name the product would pass with nothing checked.
        let loaded = metadata(source, &arguments, tools).filter(|found| {
            let mut packages = found["packages"].as_array().into_iter().flatten();
            packages.any(|package| manifest != "Cargo.toml" || package["name"] == "argani")
        });
        let Some(found) = loaded else {
            violations.push(unreadable(&format!("src/{manifest}")));
            continue;
        };
        let packages: Vec<&Value> = found["packages"].as_array().into_iter().flatten().collect();
        members.extend(
            packages
                .iter()
                .filter_map(|package| package["name"].as_str().map(str::to_owned)),
        );
        for package in packages {
            let name = package["name"].as_str().unwrap_or_default();
            let product = name == "argani" || LIBRARIES.contains(&name);
            let file = Path::new(package["manifest_path"].as_str().unwrap_or_default());
            let file = file.strip_prefix(source).map_or_else(
                |_| file.display().to_string(),
                |path| format!("src/{}", path.display()),
            );
            for dependency in package["dependencies"].as_array().into_iter().flatten() {
                let wanted = dependency["name"].as_str().unwrap_or_default();
                let listed = runtime.contains(wanted)
                    || ((!product || dependency["kind"] == "dev") && development.contains(wanted));
                // Crates of this repository are reached by path.
                let own = dependency["source"].is_null() && members.contains(wanted);
                if !listed && !own {
                    violations.push(format!(
                        "dependencies: '{file}' depends on '{wanted}', which is not listed for it; remove it or list it in {LIST}"
                    ));
                }
            }
        }
    }
    violations
}

/// The crates reached from `start` without development dependencies, each with the path that led to it.
fn reached<'a>(metadata: &'a Value, start: &str) -> Vec<(&'a str, &'a Value, String)> {
    let by_id = |list: &'a Value| -> BTreeMap<&'a str, &'a Value> {
        let items = list.as_array().into_iter().flatten();
        items
            .filter_map(|item| Some((item["id"].as_str()?, item)))
            .collect()
    };
    let packages = by_id(&metadata["packages"]);
    let nodes = by_id(&metadata["resolve"]["nodes"]);
    let name_of = |id: &str| {
        let name = packages
            .get(id)
            .and_then(|package| package["name"].as_str());
        name.unwrap_or_default()
    };
    let mut queue: VecDeque<(&str, String)> = packages
        .keys()
        .filter(|id| name_of(id) == start)
        .map(|id| (*id, start.to_owned()))
        .collect();
    let mut seen: BTreeSet<&str> = queue.iter().map(|(id, _)| *id).collect();
    let mut found = Vec::new();
    while let Some((id, path)) = queue.pop_front() {
        let Some(node) = nodes.get(id) else { continue };
        for dependency in node["deps"].as_array().into_iter().flatten() {
            let mut kinds = dependency["dep_kinds"].as_array().into_iter().flatten();
            let linked = kinds.any(|kind| kind["kind"] != "dev");
            let Some(next) = dependency["pkg"].as_str() else {
                continue;
            };
            if linked && seen.insert(next) {
                queue.push_back((next, format!("{path} -> {}", name_of(next))));
            }
        }
        found.push((name_of(id), *node, path));
    }
    found
}

fn graph(source: &Path, tools: &mut dyn Toolbox) -> Vec<String> {
    let Some(metadata) = metadata(source, &["--locked"], tools) else {
        return vec![unreadable("src/Cargo.toml")];
    };
    let allowed: toml::Table = toml::from_str(ALLOWED).unwrap_or_default();
    let crates = allowed_list(&allowed, "denied", "crates");
    let features = allowed
        .get("denied")
        .and_then(|denied| denied.get("features"));
    let mut violations = Vec::new();
    let binary = reached(&metadata, "argani");
    if binary.is_empty() {
        return vec![unreadable("src/Cargo.toml")];
    }
    for (name, node, path) in binary {
        if crates.contains(name) {
            violations.push(format!(
                "dependencies: the binary must not contain the crate '{name}' ({path}); remove the dependency that brings it in"
            ));
        }
        let banned = names(features.and_then(|features| features.get(name)));
        for feature in node["features"].as_array().into_iter().flatten() {
            if let Some(feature) = feature.as_str().filter(|feature| banned.contains(feature)) {
                violations.push(format!(
                    "dependencies: the binary must not enable the feature '{feature}' of '{name}' ({path}); disable that feature"
                ));
            }
        }
    }
    for library in LIBRARIES {
        for (name, _, path) in reached(&metadata, library) {
            if SERVER_CRATES.contains(&name) {
                violations.push(format!(
                    "dependencies: '{library}' must not depend on '{name}' ({path}); move the server code into the argani crate"
                ));
            }
        }
    }
    violations
}

/// Direct npm dependencies against the list, and every locked package against license and source.
fn npm(source: &Path) -> Vec<String> {
    let read = |file: &str| -> Option<Value> {
        serde_json::from_str(&std::fs::read_to_string(source.join(file)).ok()?).ok()
    };
    let lock = read("package-lock.json").filter(|lock| lock["packages"].is_object());
    let (Some(manifest), Some(lock)) = (read("package.json"), lock) else {
        return vec![
            "dependencies: src/package.json or src/package-lock.json cannot be read; restore both files"
                .into(),
        ];
    };
    let allowed: toml::Table = toml::from_str(ALLOWED).unwrap_or_default();
    let runtime = allowed_list(&allowed, "npm", "runtime");
    let development = allowed_list(&allowed, "npm", "development");
    let mut violations = Vec::new();
    for table in [
        "dependencies",
        "optionalDependencies",
        "peerDependencies",
        "devDependencies",
    ] {
        for (name, _) in manifest[table].as_object().into_iter().flatten() {
            let listed = runtime.contains(name.as_str())
                || (table == "devDependencies" && development.contains(name.as_str()));
            if !listed {
                violations.push(format!(
                    "dependencies: 'src/package.json' depends on '{name}', which is not listed for it; remove it or list it in {LIST}"
                ));
            }
        }
    }
    let deny: toml::Table = toml::from_str(DENY).unwrap_or_default();
    let licenses = allowed_list(&deny, "licenses", "allow");
    for (location, package) in lock["packages"].as_object().into_iter().flatten() {
        // The entry with the empty location is this project itself.
        let Some((_, name)) = location.rsplit_once("node_modules/") else {
            continue;
        };
        let license = package["license"].as_str().unwrap_or_default();
        let font = name.starts_with("@fontsource/");
        let accepted = |id: &str| licenses.contains(id) || (font && id == "OFL-1.1");
        if !satisfies(license, &accepted) {
            violations.push(format!(
                "dependencies: npm package '{name}' has the license '{license}', which is not allowed; replace the package"
            ));
        }
        // A bundled package is part of the tarball of the package that carries it.
        let registry = package["resolved"]
            .as_str()
            .is_some_and(|url| url.starts_with(REGISTRY))
            && package["integrity"].is_string();
        let bundled = package["inBundle"] == true && package["resolved"].is_null();
        if !registry && !bundled {
            violations.push(format!(
                "dependencies: npm package '{name}' does not come from the npm registry with an integrity hash; install it from {REGISTRY}"
            ));
        }
        // Only an alias has a name of its own.
        if let Some(real) = package["name"].as_str().filter(|real| *real != name) {
            violations.push(format!(
                "dependencies: npm package '{name}' is really '{real}'; depend on it by its own name"
            ));
        }
    }
    violations
}

/// Whether an SPDX expression can be met with accepted licenses only.
fn satisfies(expression: &str, accepted: &dyn Fn(&str) -> bool) -> bool {
    let spaced = expression.replace('(', " ( ").replace(')', " ) ");
    let mut words = spaced.split_whitespace().peekable();
    either(&mut words, accepted) == Some(true) && words.next().is_none()
}

type Words<'a> = std::iter::Peekable<std::str::SplitWhitespace<'a>>;

/// `OR` binds weaker than `AND`; `None` is an expression that cannot be parsed.
fn either(words: &mut Words, accepted: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut met = both(words, accepted)?;
    while words.next_if_eq(&"OR").is_some() {
        met |= both(words, accepted)?;
    }
    Some(met)
}

fn both(words: &mut Words, accepted: &dyn Fn(&str) -> bool) -> Option<bool> {
    let mut met = license(words, accepted)?;
    while words.next_if_eq(&"AND").is_some() {
        met &= license(words, accepted)?;
    }
    Some(met)
}

fn license(words: &mut Words, accepted: &dyn Fn(&str) -> bool) -> Option<bool> {
    let word = words.next()?;
    if word == "(" {
        let met = either(words, accepted)?;
        return words.next_if_eq(&")").map(|_| met);
    }
    if words.next_if_eq(&"WITH").is_some() {
        return Some(accepted(&format!("{word} WITH {}", words.next()?)));
    }
    Some(accepted(word))
}

/// Days since 1970-01-01 of a `YYYY-MM-DD` date.
fn day_number(date: &str) -> Option<i64> {
    let mut parts = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    );
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    // Years that start in March put the leap day last.
    let year = year - i64::from(month <= 2);
    let day_of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let leap_days = year.div_euclid(4) - year.div_euclid(100) + year.div_euclid(400);
    Some(year * 365 + leap_days + day_of_year - 719_468)
}

fn today() -> i64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    elapsed.map_or(0, |elapsed| {
        i64::try_from(elapsed.as_secs() / 86_400).unwrap_or(i64::MAX)
    })
}

/// Every ignored advisory needs a reason, the day it was made, and an end at most 90 days later.
fn exceptions(deny: &str, today: i64) -> Vec<String> {
    let table: toml::Table = toml::from_str(deny).unwrap_or_default();
    let ignored = table
        .get("advisories")
        .and_then(|advisories| advisories.get("ignore")?.as_array());
    let valid = |entry: &toml::Value| -> Option<bool> {
        let (created, why) = entry
            .get("reason")?
            .as_str()?
            .strip_prefix("created ")?
            .split_once(": ")?;
        let created = day_number(created)?;
        let expiry = day_number(entry.get("expiry")?.as_str()?)?;
        Some(
            !why.trim().is_empty()
                && created <= today
                && today <= expiry
                && expiry - created <= LONGEST_EXCEPTION_DAYS,
        )
    };
    ignored
        .into_iter()
        .flatten()
        .filter(|entry| valid(entry) != Some(true))
        .map(|entry| {
            format!(
                "dependencies: 'src/deny.toml' has an advisory exception that is incomplete, expired, or longer than {LONGEST_EXCEPTION_DAYS} days: {entry}; give it reason = \"created YYYY-MM-DD: why\" and a current expiry"
            )
        })
        .collect()
}

#[cfg(test)]
mod tests;
