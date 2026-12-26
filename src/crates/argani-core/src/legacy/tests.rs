//! Behavior that stays as it was (FR-QAS-015), against outputs recorded once from the old
//! implementation at commit be122c3. The recordings are plain files; nothing here runs it.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::time::UNIX_EPOCH;

use argani_platform::lock::Lock;
use serde_json::{Value, json};

use crate::guard::testing::{Fixture, REVIEW_CODE};
use crate::guard::{Caller, Change};
use crate::home::testing::{directory, holder, home, locks, register};
use crate::home::{ArganiHome, Column, Error, History};

/// The cases of one recording.
fn recorded(content: &str) -> Vec<Value> {
    let document: Value = serde_json::from_str(content).unwrap();
    document["cases"].as_array().unwrap().clone()
}

macro_rules! recording {
    ($name:literal) => {
        recorded(include_str!(concat!(
            "../../../../tests/server/fixtures/legacy-behavior/",
            $name,
            ".json"
        )))
    };
}

fn text(value: &Value) -> &str {
    value.as_str().unwrap()
}

#[test]
fn locates_the_home_as_before() {
    let user_home = Path::new("/users/ana");
    for case in recording!("home-location") {
        let variable = case["variable"].as_str().map(std::ffi::OsStr::new);
        let found = ArganiHome::locate(variable, Some(user_home))
            .ok()
            .map(|home| {
                home.root()
                    .display()
                    .to_string()
                    .replace("/users/ana", "$HOME")
            });
        assert_eq!(found.as_deref(), case["home"].as_str(), "{case}");
    }
}

/// The old `paths` held directories and patterns; the patterns are now `workingPaths`.
#[test]
fn resolves_a_directory_as_before() {
    let (folder, home) = home();
    home.ensure().unwrap();
    let root = directory(folder.path(), "tree");
    let expand = |path: &Value| text(path).replace("$ROOT", root.to_str().unwrap());
    let mut cases = recording!("directory-resolution").into_iter();

    let registry = cases.next().unwrap();
    for (number, (name, entries)) in registry["projects"].as_object().unwrap().iter().enumerate() {
        let (patterns, paths): (Vec<String>, Vec<String>) = entries
            .as_array()
            .unwrap()
            .iter()
            .map(expand)
            .partition(|path| path.contains(['*', '?']));
        for path in &paths {
            fs::create_dir_all(path).unwrap();
        }
        let prefix = format!("P{}", char::from(b'A' + u8::try_from(number).unwrap()));
        let first = directory(folder.path(), name);
        register(&home, name, &prefix, &first, json!({})).unwrap();
        let file = home.project_file(name);
        let mut settings: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        settings["paths"] = json!(paths);
        settings["workingPaths"] = json!(patterns);
        fs::write(file, settings.to_string()).unwrap();
    }

    for case in cases {
        let directory = root.join(text(&case["directory"]));
        fs::create_dir_all(&directory).unwrap();
        let found = match home.resolve(&directory) {
            Ok(found) => {
                let shown = found.root.display().to_string();
                json!([
                    found.project,
                    shown.replace(root.to_str().unwrap(), "$ROOT")
                ])
            }
            Err(Error::ProjectNotRegistered { .. }) => json!("not-registered"),
            Err(Error::RegistryInconsistent { .. }) => json!("conflict"),
            Err(error) => panic!("{error:?}"),
        };
        assert_eq!(found, case["result"], "{case}");
    }
}

#[test]
fn judges_line_one_as_before() {
    let fixture = Fixture::new();
    fixture.claim(
        Some("s1"),
        &[
            ("argani:reviewer", &[REVIEW_CODE]),
            ("argani:approver", &["decision.md"]),
        ],
    );
    for case in recording!("verdict-line") {
        let decision = fixture.judge(
            Caller::Subagent(text(&case["agent"])),
            text(&case["file"]),
            Change::Write(Some(text(&case["content"]))),
        );
        assert_eq!(
            fixture.name(decision) == "allow",
            case["decision"] == "allow",
            "{case}"
        );
    }
}

#[test]
fn adds_a_stage_to_the_history_as_before() {
    let (_folder, home) = home();
    home.ensure().unwrap();
    let task = home.root().join("task");
    fs::create_dir_all(&task).unwrap();
    let locks = locks(&home);
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 1,
    };
    let guard = locks.acquire(&lock, &holder()).unwrap();

    for case in recording!("stage-history") {
        let column: Column = serde_json::from_value(case["column"].clone()).unwrap();
        let added = History::record_stage(
            &task,
            &guard,
            UNIX_EPOCH,
            text(&case["stage"]),
            column,
            case["reason"].as_str(),
        )
        .unwrap();
        assert_eq!(json!(added), case["added"], "{case}");
    }
}

/// Only what is kept: that a home which is already there keeps its modes. The old
/// implementation made a new home with the modes of the umask, which is not kept.
#[test]
fn keeps_the_modes_of_a_home_that_is_there_as_before() {
    let (_folder, home) = home();
    let cases = recording!("existing-modes");
    fs::create_dir_all(home.root().join("projects/web")).unwrap();
    fs::write(home.root().join("projects/web/project.json"), "{}").unwrap();
    fs::write(home.root().join("home.json"), "{\"schemaVersion\":1}").unwrap();
    let mode = |case: &Value, key: &str| u32::from_str_radix(text(&case[key]), 8).unwrap();
    let path = |case: &Value| home.root().join(text(&case["path"]));
    for case in &cases {
        fs::set_permissions(path(case), fs::Permissions::from_mode(mode(case, "before"))).unwrap();
    }

    home.ensure().unwrap();

    for case in &cases {
        let found = fs::metadata(path(case)).unwrap().permissions().mode() & 0o7777;
        assert_eq!(found, mode(case, "after"), "{case}");
    }
}
