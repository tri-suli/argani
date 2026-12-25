//! The Cargo workspace: crates and their dependencies, test targets, and tool configuration files.

use std::collections::BTreeSet;
use std::process::Command;

use serde_json::Value;

use super::repository::{DATA_FOLDERS, Report, Repository};

const MANIFEST: &str = "src/Cargo.toml";
const EDITION: &str = "2024";
const PRODUCT_CRATES: [(&str, &str, &[&str]); 4] = [
    (
        "argani",
        "src",
        &["argani-core", "argani-messages", "argani-platform"],
    ),
    (
        "argani-core",
        "src/crates/argani-core",
        &["argani-messages", "argani-platform"],
    ),
    ("argani-messages", "src/crates/argani-messages", &[]),
    ("argani-platform", "src/crates/argani-platform", &[]),
];
const BINARY_NAME: &str = "argani";
const BINARY_PATH: &str = "src/app/main.rs";
const ALIASES: [&str; 2] = [".cargo/config.toml", "src/.cargo/config.toml"];
/// Test targets that only their own stage or command runs.
pub const SEPARATE_TARGETS: [(&str, &str); 2] = [
    (
        "end_to_end",
        "set it so the target runs only in the end-to-end stage",
    ),
    (
        "stage_model",
        "set it so the target runs only in 'cargo xtask stage-model'",
    ),
];
const PLATFORM: &str = "argani-platform";
/// The least that `[workspace.lints]` holds.
const WORKSPACE_LINTS: [(&str, &str, &str); 4] = [
    ("rust", "unsafe_code", "forbid"),
    ("clippy", "unwrap_used", "deny"),
    ("clippy", "expect_used", "deny"),
    ("clippy", "panic", "deny"),
];
/// The least that the own tables of argani-platform hold.
const PLATFORM_LINTS: [(&str, &str, &str); 5] = [
    ("rust", "unsafe_code", "deny"),
    ("clippy", "unwrap_used", "deny"),
    ("clippy", "expect_used", "deny"),
    ("clippy", "panic", "deny"),
    ("clippy", "undocumented_unsafe_blocks", "deny"),
];
/// Tool configuration files that exist in one place only.
const CONFIGURATION_FILES: [(&str, &str); 10] = [
    ("rust-toolchain.toml", "rust-toolchain.toml"),
    ("clippy.toml", "src/clippy.toml"),
    ("deny.toml", "src/deny.toml"),
    ("tool-versions.toml", "src/xtask/data/tool-versions.toml"),
    (
        "allowed-dependencies.toml",
        "src/xtask/data/allowed-dependencies.toml",
    ),
    ("package.json", "src/package.json"),
    ("package-lock.json", "src/package-lock.json"),
    ("tsconfig.json", "src/tsconfig.json"),
    ("vite.config.ts", "src/vite.config.ts"),
    ("playwright.config.ts", "src/playwright.config.ts"),
];
/// Files that may not exist at all.
const FORBIDDEN_FILES: [(&str, &str); 4] = [
    ("rustfmt.toml", "formatting uses the default rustfmt style"),
    (".rustfmt.toml", "formatting uses the default rustfmt style"),
    (
        ".clippy.toml",
        "the clippy configuration is src/clippy.toml",
    ),
    (
        "rust-toolchain",
        "the toolchain file is rust-toolchain.toml",
    ),
];
pub fn check(repository: &Repository, report: &mut Report) {
    configuration_files(repository, report);
    test_folders(repository, report);
    aliases(repository, report);
    let manifest = repository
        .text(MANIFEST)
        .and_then(|text| toml::from_str::<toml::Table>(&text).ok());
    let Some(manifest) = manifest else {
        report.add(MANIFEST, format!("structure: '{MANIFEST}' is missing or not readable TOML; restore the workspace manifest"));
        return;
    };
    let shared = manifest.get("workspace").and_then(|w| w.get("lints"));
    lint_levels(
        MANIFEST,
        "workspace.lints",
        shared,
        &WORKSPACE_LINTS,
        report,
    );
    release_profile(&manifest, report);
    default_members(&manifest, report);
    test_targets(repository, &manifest, report);
    match metadata(repository) {
        Some(metadata) => crates(repository, &metadata, report),
        None => report.add(MANIFEST, format!("structure: '{MANIFEST}' cannot be loaded by 'cargo metadata'; run it and fix the error it prints")),
    }
}

fn metadata(repository: &Repository) -> Option<Value> {
    let output = Command::new("cargo")
        .args([
            "metadata",
            "--no-deps",
            "--offline",
            "--format-version",
            "1",
            "--manifest-path",
            MANIFEST,
        ])
        .current_dir(&repository.root)
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| serde_json::from_slice(&output.stdout).ok())?
}

fn list(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}

fn crates(repository: &Repository, metadata: &Value, report: &mut Report) {
    let toolchain = repository
        .text("rust-toolchain.toml")
        .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
        .and_then(|table| {
            table
                .get("toolchain")?
                .get("channel")?
                .as_str()
                .map(str::to_owned)
        });
    let root = repository
        .root
        .canonicalize()
        .unwrap_or_else(|_| repository.root.clone());
    let relative = |path: &Value| {
        let path = std::path::Path::new(path.as_str().unwrap_or_default());
        path.strip_prefix(&root)
            .unwrap_or(path)
            .to_string_lossy()
            .into_owned()
    };
    let mut member_folders = BTreeSet::new();
    let mut argani_binary = false;
    for package in list(&metadata["packages"]) {
        let name = package["name"].as_str().unwrap_or_default();
        let manifest = relative(&package["manifest_path"]);
        let folder = manifest.trim_end_matches("/Cargo.toml").to_owned();
        member_folders.insert(folder.clone());
        member_lints(repository, name, &manifest, report);
        if package["edition"] != EDITION {
            report.add(&manifest, format!("structure: '{manifest}' does not use edition {EDITION}; set edition = \"{EDITION}\""));
        }
        if let Some(toolchain) = &toolchain
            && package["rust_version"].as_str() != Some(toolchain)
        {
            report.add(&manifest, format!("structure: crate '{name}' has a rust-version other than '{toolchain}'; set it to the channel of rust-toolchain.toml"));
        }
        let product = PRODUCT_CRATES
            .iter()
            .find(|(product, _, _)| *product == name);
        for dependency in list(&package["dependencies"]) {
            let dependency = dependency["name"].as_str().unwrap_or_default();
            if dependency == "laravel"
                || dependency.starts_with("laravel-")
                || dependency.starts_with("laravel_")
            {
                report.add(&manifest, format!("layout: '{manifest}' depends on the crate '{dependency}', whose name starts with 'laravel'; remove the dependency and use the crates listed in src/xtask/data/allowed-dependencies.toml"));
            }
            let Some((_, _, allowed)) = product else {
                continue;
            };
            if dependency == "xtask" {
                report.add(&manifest, format!("structure: product crate '{name}' depends on 'xtask'; move the shared code into a product crate"));
            } else if PRODUCT_CRATES
                .iter()
                .any(|(other, _, _)| *other == dependency)
                && !allowed.contains(&dependency)
            {
                report.add(&manifest, format!("structure: crate '{name}' must not depend on '{dependency}'; move the code to a crate that '{name}' may depend on"));
            }
        }
        for target in list(&package["targets"]) {
            if !list(&target["kind"]).iter().any(|kind| kind == "bin") || product.is_none() {
                continue;
            }
            let source = relative(&target["src_path"]);
            if name != BINARY_NAME {
                report.add(&source, format!("structure: only the '{BINARY_NAME}' crate may define a binary target among product crates; found one in '{folder}'; move the code into a library module"));
            } else if target["name"] == BINARY_NAME && source == BINARY_PATH {
                argani_binary = true;
            } else {
                report.add(&source, format!("structure: '{source}' is a binary target other than '{BINARY_NAME}' at {BINARY_PATH}; keep that single binary"));
            }
        }
    }
    if !argani_binary {
        report.add(MANIFEST, format!("structure: '{MANIFEST}' does not define the binary '{BINARY_NAME}' at {BINARY_PATH}; add the [[bin]] entry"));
    }
    for (name, folder, _) in PRODUCT_CRATES {
        if !member_folders.contains(folder) {
            report.add(
                folder,
                format!(
                    "structure: '{folder}' is missing the crate '{name}'; add it to the workspace"
                ),
            );
        }
    }
    let crate_folders: BTreeSet<&str> = repository
        .files_in("src/crates/", "")
        .filter_map(|path| {
            path["src/crates/".len()..]
                .split_once('/')
                .map(|(name, _)| name)
        })
        .collect();
    for name in crate_folders {
        let folder = format!("src/crates/{name}");
        if !PRODUCT_CRATES
            .iter()
            .any(|(_, listed, _)| *listed == folder)
        {
            report.add(&folder, format!("structure: '{folder}' is not a listed product crate; put the code in argani, argani-core, argani-messages, or argani-platform"));
        }
        if !member_folders.contains(&folder) {
            report.add(&folder, format!("structure: '{folder}' is not a workspace member; add it to the workspace members in src/Cargo.toml or remove it"));
        }
    }
}

fn member_lints(repository: &Repository, name: &str, path: &str, report: &mut Report) {
    let lints = repository
        .text(path)
        .and_then(|text| toml::from_str::<toml::Table>(&text).ok())
        .and_then(|table| table.get("lints").cloned());
    if name == PLATFORM {
        lint_levels(path, "lints", lints.as_ref(), &PLATFORM_LINTS, report);
    } else if lints.and_then(|l| l.get("workspace")?.as_bool()) != Some(true) {
        report.add(
            path,
            format!(
                "structure: '{path}' does not set lints.workspace = true; add it under [lints]"
            ),
        );
    }
}

/// A level is written as a string or as `{ level = "..." }`.
fn lint_levels(
    path: &str,
    table: &str,
    lints: Option<&toml::Value>,
    wanted: &[(&str, &str, &str)],
    report: &mut Report,
) {
    for (group, lint, level) in wanted {
        let found = lints
            .and_then(|l| l.get(group)?.get(lint))
            .and_then(|value| value.as_str().or_else(|| value.get("level")?.as_str()));
        // `forbid` is stricter than `deny`.
        if found != Some(level) && !(*level == "deny" && found == Some("forbid")) {
            report.add(
                path,
                format!(
                    "structure: '{path}' does not set {table}.{group}.{lint} to \"{level}\"; set it"
                ),
            );
        }
    }
}

fn release_profile(manifest: &toml::Table, report: &mut Report) {
    let profile = manifest
        .get("profile")
        .and_then(|profile| profile.get("release"));
    if profile
        .and_then(|p| p.get("strip"))
        .and_then(toml::Value::as_bool)
        != Some(true)
    {
        report.add(
            MANIFEST,
            format!("structure: '{MANIFEST}' does not set profile.release.strip to true; add it"),
        );
    }
    for key in ["panic", "debug-assertions"] {
        let value = profile.and_then(|p| p.get(key));
        if value.is_some_and(|v| v.as_str() == Some("abort") || v.as_bool() == Some(true)) {
            report.add(
                MANIFEST,
                format!("structure: '{MANIFEST}' sets profile.release.{key}; remove it"),
            );
        }
    }
}

fn default_members(manifest: &toml::Table, report: &mut Report) {
    let members: Vec<&str> = manifest
        .get("workspace")
        .and_then(|workspace| workspace.get("default-members"))
        .and_then(toml::Value::as_array)
        .map(|members| members.iter().filter_map(toml::Value::as_str).collect())
        .unwrap_or_default();
    for (name, folder, _) in PRODUCT_CRATES {
        // Paths are written relative to src/; the root package is ".".
        let member = folder.strip_prefix("src/").unwrap_or(".");
        if !members.contains(&member) {
            report.add(MANIFEST, format!("structure: product crate '{name}' is not in default-members of {MANIFEST}; add it to workspace.default-members"));
        }
    }
    if members.contains(&"xtask") {
        report.add(MANIFEST, format!("structure: 'xtask' is in default-members of {MANIFEST}; remove it from workspace.default-members"));
    }
}

fn declared_tests(manifest: &toml::Table) -> &[toml::Value] {
    manifest
        .get("test")
        .and_then(toml::Value::as_array)
        .map_or(&[], Vec::as_slice)
}

pub fn test_target_names(manifest: &str) -> Vec<String> {
    toml::from_str::<toml::Table>(manifest)
        .map(|manifest| {
            declared_tests(&manifest)
                .iter()
                .filter_map(|test| test.get("name")?.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

fn test_targets(repository: &Repository, manifest: &toml::Table, report: &mut Report) {
    let tests = declared_tests(manifest);
    let folder = "src/tests/server/feature/";
    for path in repository.files_in(folder, ".rs") {
        let is_target = match path[folder.len()..]
            .split('/')
            .collect::<Vec<_>>()
            .as_slice()
        {
            [_] => true,
            [directory, "main.rs"] => *directory != "common",
            _ => false,
        };
        let declared = tests.iter().any(|test| {
            test.get("path").and_then(toml::Value::as_str) == path.strip_prefix("src/")
        });
        if is_target && !declared {
            report.add(path, format!("structure: '{path}' is a test file without a [[test]] entry in {MANIFEST}; add the entry or move the file out of {folder}"));
        }
    }
    for test in tests {
        let name = test
            .get("name")
            .and_then(toml::Value::as_str)
            .unwrap_or_default();
        let flow = test
            .get("path")
            .and_then(toml::Value::as_str)
            .is_some_and(|path| path.starts_with("tests/server/feature/"));
        let disabled = test.get("test").and_then(toml::Value::as_bool) == Some(false);
        if flow
            && disabled
            && !SEPARATE_TARGETS
                .iter()
                .any(|(separate, _)| *separate == name)
        {
            report.add(MANIFEST, format!("structure: the test target '{name}' in {MANIFEST} must not set test = false; remove it so the flow test runs in the rust-tests stage"));
        }
        for (name, way_out) in SEPARATE_TARGETS {
            if test.get("name").and_then(toml::Value::as_str) == Some(name)
                && test.get("test").and_then(toml::Value::as_bool) != Some(false)
            {
                report.add(MANIFEST, format!("structure: the test target '{name}' in {MANIFEST} must set test = false; {way_out}"));
            }
        }
    }
}

fn test_folders(repository: &Repository, report: &mut Report) {
    for path in &repository.files {
        if path.starts_with("src/tests/")
            || DATA_FOLDERS.iter().any(|folder| path.starts_with(folder))
        {
            continue;
        }
        let folders: Vec<&str> = path.split('/').collect();
        if let Some(index) = folders[..folders.len() - 1]
            .iter()
            .position(|name| *name == "tests")
        {
            let folder = folders[..=index].join("/");
            report.add(&folder, format!("structure: '{folder}' is a test folder outside src/tests/; move it under src/tests/server/ or src/tests/web/"));
        }
    }
}

fn aliases(repository: &Repository, report: &mut Report) {
    for path in ALIASES {
        let Some(text) = repository.text(path) else {
            continue;
        };
        let only_alias = toml::from_str::<toml::Table>(&text).is_ok_and(|table| {
            table.len() == 1
                && table
                    .get("alias")
                    .and_then(toml::Value::as_table)
                    .is_some_and(|alias| alias.len() == 1 && alias.contains_key("xtask"))
        });
        if !only_alias {
            report.add(path, format!("structure: '{path}' may only define the 'xtask' alias; remove the other tables and keys from this file"));
        }
    }
}

fn configuration_files(repository: &Repository, report: &mut Report) {
    for path in &repository.files {
        let name = path.rsplit('/').next().unwrap_or(path);
        if let Some((_, reason)) = FORBIDDEN_FILES.iter().find(|(file, _)| *file == name) {
            report.add(
                path,
                format!("structure: '{path}' is not allowed; {reason}; remove the file"),
            );
        }
        if DATA_FOLDERS.iter().any(|folder| path.starts_with(folder)) {
            continue;
        }
        if let Some((_, place)) = CONFIGURATION_FILES.iter().find(|(file, _)| *file == name)
            && path != place
        {
            report.add(path, format!("structure: '{path}' is a tool configuration file in the wrong place; its only place is {place}"));
        }
    }
}

#[cfg(test)]
mod tests;
