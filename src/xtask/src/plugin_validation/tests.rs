use std::path::PathBuf;

use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::check::tests::{METADATA, Recorder, metadata};

const EMPTY_LIST: &str =
    r#"{"name": "argani", "owner": {"name": "o"}, "description": "d", "plugins": []}"#;
const PLUGIN: &str = r#"{"name": "argani", "description": "d", "author": {"name": "a"}}"#;

/// The validator reports real paths, and the temporary folder of macOS is behind a symlink.
fn real_path(root: &TempDir) -> PathBuf {
    root.path().canonicalize().unwrap()
}

fn repository(marketplace: &str, plugin: &str) -> TempDir {
    let root = TempDir::new().unwrap();
    for (path, content) in [
        (MARKETPLACE, marketplace),
        ("plugins/argani/.claude-plugin/plugin.json", plugin),
    ] {
        let file = root.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    std::fs::create_dir_all(root.path().join("src")).unwrap();
    root
}

fn run(root: &TempDir, version: &str, tools: &mut Recorder) -> (bool, Vec<String>) {
    tools
        .outputs
        .insert(METADATA.into(), metadata(root.path(), version));
    let mut lines = Vec::new();
    let passed = check(&real_path(root), tools, &mut |line| lines.push(line));
    (passed, lines)
}

/// The pinned `claude` on the plugin folder with this manifest.
fn validated(plugin: &str) -> (bool, Vec<String>) {
    let mut tools = Recorder {
        real: Some("claude"),
        ..Recorder::default()
    };
    let root = repository(EMPTY_LIST, plugin);
    let mut lines = Vec::new();
    let mut say = |line| lines.push(line);
    let passed = validate(
        &real_path(&root),
        "plugins/argani",
        false,
        &mut tools,
        &mut say,
    );
    (passed, lines)
}

/// Scripted reports: `report` for the folder `folder`, a clean one for the other.
fn judged(folder: &str, code: i32, report: &str, version: &str, marketplace: &str) -> bool {
    let mut tools = Recorder::default();
    for each in [".", "plugins/argani"] {
        let clean = json!({"success": true, "manifest": {}, "contents": []}).to_string();
        let answer = if each == folder {
            (code, report.to_owned(), String::new())
        } else {
            (0, clean, String::new())
        };
        tools
            .results
            .insert(format!("claude plugin validate --json {each}"), answer);
    }
    run(&repository(marketplace, PLUGIN), version, &mut tools).0
}

fn report(success: bool, place: &str, list: &str, at: Option<&str>) -> String {
    let mut finding = json!({"message": "m"});
    if let Some(at) = at {
        finding["path"] = json!(at);
    }
    let mut report = json!({"success": success, "manifest": {}, "contents": [{}]});
    let part = if place == "manifest" {
        &mut report["manifest"]
    } else {
        &mut report["contents"][0]
    };
    part[list] = json!([finding]);
    report.to_string()
}

// req: FR-TEC-014 AC 3, FR-TEC-014 AC 4, FR-STR-009 AC 9
#[test]
fn the_pinned_claude_judges_the_plugin_manifest() {
    let (passed, lines) = validated(PLUGIN);
    assert!(passed, "{lines:?}");

    for (plugin, field) in [
        (r#"{"name": "argani", "description": "d"}"#, "author"),
        (
            r#"{"name": "argani", "author": {"name": "a"}}"#,
            "description",
        ),
        (
            r#"{"name": "argani", "description": "d", "author": {"name": "a"}, "colour": 1}"#,
            "colour",
        ),
    ] {
        let (passed, lines) = validated(plugin);
        assert!(!passed, "{field}");
        let start = format!(
            "plugin: validation of 'plugins/argani/.claude-plugin/plugin.json' failed: {field}: "
        );
        assert!(
            lines.iter().any(|line| line.starts_with(&start)),
            "{lines:?}"
        );
    }
}

// req: FR-TEC-014 AC 5
#[test]
fn the_pinned_claude_reports_plugin_findings_of_a_marketplace_folder_in_contents() {
    let root = TempDir::new().unwrap();
    let folder = root.path().join(".claude-plugin");
    std::fs::create_dir_all(&folder).unwrap();
    let listed = r#"{"name": "m", "owner": {"name": "o"}, "description": "d",
        "plugins": [{"name": "argani", "source": "./"}]}"#;
    std::fs::write(folder.join("marketplace.json"), listed).unwrap();
    let unknown = r#"{"name": "argani", "description": "d", "author": {"name": "a"}, "colour": 1}"#;
    std::fs::write(folder.join("plugin.json"), unknown).unwrap();
    let mut tools = Recorder {
        real: Some("claude"),
        ..Recorder::default()
    };
    let mut lines = Vec::new();

    assert!(!validate(
        root.path(),
        ".",
        false,
        &mut tools,
        &mut |line| lines.push(line)
    ));
    assert!(
        lines
            .iter()
            .any(|line| line.contains("plugin.json' failed: colour: ")),
        "{lines:?}"
    );
}

// req: FR-TEC-014 AC 5
#[test]
fn only_a_version_warning_is_accepted() {
    for place in ["manifest", "contents"] {
        let passes = |list, at, success, code| {
            let report = report(success, place, list, at);
            judged("plugins/argani", code, &report, "1.0.0-dev", EMPTY_LIST)
        };
        assert!(passes("warnings", Some("version"), true, 0), "{place}");
        assert!(!passes("warnings", Some("author"), true, 0), "{place}");
        assert!(!passes("warnings", None, true, 0), "{place}");
        assert!(!passes("errors", Some("version"), true, 0), "{place}");
        assert!(!passes("warnings", Some("version"), false, 0), "{place}");
        assert!(!passes("warnings", Some("version"), true, 1), "{place}");
    }
}

// req: FR-TEC-014 AC 7
#[test]
fn an_empty_plugin_list_is_accepted_up_to_the_first_release() {
    let warning = report(true, "manifest", "warnings", Some("plugins"));
    for (version, expected) in [
        ("1.0.0-dev", true),
        ("1.0.0", true),
        ("1.0.1", false),
        ("1.1.0-dev", false),
    ] {
        let passed = judged(".", 0, &warning, version, EMPTY_LIST);
        assert_eq!(passed, expected, "{version}");
    }
    let listed = r#"{"plugins": [{"name": "argani"}]}"#;
    assert!(!judged(".", 0, &warning, "1.0.0", listed));
    assert!(!judged("plugins/argani", 0, &warning, "1.0.0", EMPTY_LIST));
}

// req: FR-TEC-014 AC 6, FR-STR-009 AC 19
#[test]
fn copies_the_stderr_of_a_validator_that_failed() {
    let mut tools = Recorder::default();
    for folder in [".", "plugins/argani"] {
        tools.results.insert(
            format!("claude plugin validate --json {folder}"),
            (2, String::new(), "EACCES: cannot read the path\n".into()),
        );
    }

    let (passed, lines) = run(&repository(EMPTY_LIST, PLUGIN), "1.0.0-dev", &mut tools);

    assert!(!passed);
    assert_eq!(
        lines[0],
        "plugin: validator failed on '.': EACCES: cannot read the path; check that the path exists and the installed Claude Code matches src/xtask/data/tool-versions.toml"
    );
}

// req: FR-TEC-014 AC 5
#[test]
fn a_report_without_its_two_parts_does_not_pass() {
    for report in [
        r#"{"success": true, "contents": []}"#,
        r#"{"success": true, "manifest": {}}"#,
        r#"{"success": true, "manifest": null, "contents": []}"#,
        r#"{"success": true, "manifest": {}, "contents": {}}"#,
    ] {
        assert!(!judged(".", 0, report, "1.0.0-dev", EMPTY_LIST), "{report}");
    }
}

#[test]
fn prints_the_findings_of_the_plugin_directory_without_failing() {
    let report = json!({"success": true, "manifest": {}, "contents": [], "directory": {"findings": [
        {"code": "README_TRIVIAL", "file": "README.md", "message": "too short"},
        {"code": "ICON_MISSING", "file": "plugin.json", "message": "no icon"},
    ]}});
    let mut tools = Recorder::default();
    for folder in [".", "plugins/argani"] {
        tools.results.insert(
            format!("claude plugin validate --json {folder}"),
            (0, report.to_string(), String::new()),
        );
    }

    let (passed, lines) = run(&repository(EMPTY_LIST, PLUGIN), "1.0.0-dev", &mut tools);

    assert!(passed, "{lines:?}");
    assert_eq!(
        lines[..2],
        [
            "plugin: directory finding README_TRIVIAL in 'README.md', not a failure: too short",
            "plugin: directory finding ICON_MISSING in 'plugin.json', not a failure: no icon",
        ]
    );
}
