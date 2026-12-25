//! The `plugin-validation` stage: `claude plugin validate` for the marketplace and for the plugin.

use std::path::Path;

use serde_json::Value;

use crate::process::Toolbox;
use crate::product::{Workspace, shown};

const MARKETPLACE: &str = ".claude-plugin/marketplace.json";
/// The empty plugin list of the marketplace is accepted up to this version.
const FIRST_RELEASE: [u64; 3] = [1, 0, 0];

pub fn check(root: &Path, tools: &mut dyn Toolbox, say: &mut impl FnMut(String)) -> bool {
    let Some(version) = Workspace::read(&root.join("src"), tools).map(|found| found.version) else {
        say("plugin: 'cargo metadata' failed; run it in src/ and fix the error it prints".into());
        return false;
    };
    let empty_list_accepted = up_to_first_release(&version) && lists_no_plugin(root);
    let mut passed = true;
    for (folder, accepts_empty_list) in [(".", empty_list_accepted), ("plugins/argani", false)] {
        passed &= validate(root, folder, accepts_empty_list, tools, say);
    }
    passed
}

fn up_to_first_release(version: &str) -> bool {
    let core = version.split(['-', '+']).next().unwrap_or_default();
    let numbers: Result<Vec<u64>, _> = core.split('.').map(str::parse).collect();
    numbers.is_ok_and(|numbers| numbers.as_slice() <= FIRST_RELEASE.as_slice())
}

fn lists_no_plugin(root: &Path) -> bool {
    std::fs::read_to_string(root.join(MARKETPLACE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .is_some_and(|manifest| manifest["plugins"].as_array().is_some_and(Vec::is_empty))
}

fn validate(
    root: &Path,
    folder: &str,
    accepts_empty_list: bool,
    tools: &mut dyn Toolbox,
    say: &mut impl FnMut(String),
) -> bool {
    let command = ["claude", "plugin", "validate", "--json", folder];
    let Some(captured) = tools.output(root, &command) else {
        say(validator_failed(folder, "cannot start 'claude'"));
        return false;
    };
    let report = serde_json::from_str::<Value>(&captured.stdout);
    let (false, Ok(report)) = (captured.code == Some(2), report) else {
        say(validator_failed(folder, captured.stderr.trim()));
        return false;
    };
    // Findings for a listing in the plugin directory, which this repository does not ask for.
    for finding in report["directory"]["findings"]
        .as_array()
        .into_iter()
        .flatten()
    {
        say(format!(
            "plugin: directory finding {} in '{}', not a failure: {}",
            finding["code"].as_str().unwrap_or("(no code)"),
            finding["file"].as_str().unwrap_or(folder),
            finding["message"].as_str().unwrap_or("(no message)")
        ));
    }
    let entries = report["contents"].as_array().into_iter().flatten();
    let mut findings = Vec::new();
    if !report["manifest"].is_object() || !report["contents"].is_array() {
        findings.push(format!(
            "plugin: validation of '{folder}' failed: (no path): the report has no 'manifest' object and 'contents' list; check the version of Claude Code"
        ));
    }
    for part in std::iter::once(&report["manifest"]).chain(entries) {
        let file = part["file"]
            .as_str()
            .map_or_else(|| folder.to_owned(), |file| shown(root, Path::new(file)));
        for (list, is_warning) in [("errors", false), ("warnings", true)] {
            for finding in part[list].as_array().into_iter().flatten() {
                let at = finding["path"].as_str();
                let accepted = is_warning
                    && (at == Some("version") || (at == Some("plugins") && accepts_empty_list));
                if !accepted {
                    findings.push(format!(
                        "plugin: validation of '{file}' failed: {}: {}; fix the field named in the finding",
                        at.unwrap_or("(no path)"),
                        finding["message"].as_str().unwrap_or("(no message)")
                    ));
                }
            }
        }
    }
    if findings.is_empty() && (report["success"] != true || captured.code != Some(0)) {
        findings.push(format!(
            "plugin: validation of '{folder}' failed: success: the validator reports a failure without a finding; run 'claude plugin validate {folder}'"
        ));
    }
    let passed = findings.is_empty();
    findings.into_iter().for_each(say);
    passed
}

fn validator_failed(folder: &str, stderr: &str) -> String {
    format!(
        "plugin: validator failed on '{folder}': {stderr}; check that the path exists and the installed Claude Code matches src/xtask/data/tool-versions.toml"
    )
}

#[cfg(test)]
mod tests;
