//! Process recorder (FR-QAS-009): wrappers on `PATH` and the closed table of programs that the
//! binary may run directly.
//!
//! Limits of this layer:
//! - programs run by absolute path (`/bin/sh`), and programs that are not on the `PATH` of the
//!   test, are recorded only when the `runner` module of a debug binary starts them and the test
//!   gives the binary `ARGANI_TEST_RUNNER_LOG` set to `runner_log()`;
//! - what a child starts through `/bin/sh -c` has another parent and is not judged;
//! - a project command with quotes or with a variable before the program is wrongly refused when
//!   the shell replaces itself with it;
//! - the launcher and the binary share a process id, so what the launcher itself runs (`uname`,
//!   `chmod`) is wrongly refused when it is recorded;
//! - the office server is a process of its own that no test starts, so what it runs is not judged
//!   until phase 5.

use std::ffi::OsString;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::process::{inherited_path, was_started, write_file};

/// Subcommands of git that change a repository (PRD-14 section 10.6).
const CHANGING_GIT_SUBCOMMANDS: [&str; 27] = [
    "add",
    "am",
    "apply",
    "branch",
    "checkout",
    "cherry-pick",
    "clean",
    "clone",
    "commit",
    "config",
    "fetch",
    "gc",
    "init",
    "merge",
    "mv",
    "pull",
    "push",
    "rebase",
    "reset",
    "restore",
    "revert",
    "rm",
    "stash",
    "switch",
    "tag",
    "update-ref",
    "worktree",
];

#[derive(Clone, Debug)]
pub struct Call {
    pub program: String,
    pub arguments: Vec<String>,
    pub directory: PathBuf,
    /// Process id of the caller.
    pub parent: u32,
}

impl Call {
    fn line(&self) -> String {
        [std::slice::from_ref(&self.program), &self.arguments]
            .concat()
            .join(" ")
    }
}

/// What the table allows in the situation of one test.
#[derive(Default)]
pub struct Allowed {
    /// Text and working directory of every project command that has a `command` event.
    pub project_commands: Vec<(String, PathBuf)>,
    /// The launcher, only while `factory start` runs.
    pub factory_start: Option<PathBuf>,
    /// Office runs, there is a display, and `ARGANI_NO_BROWSER` is not `1`.
    pub browser: bool,
}

pub struct Recorder {
    folder: TempDir,
}

impl Recorder {
    /// Wraps `git` and `sh`, and replaces `claude` and the browser openers.
    pub fn new() -> Self {
        let recorder = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(recorder.records()).unwrap();
        recorder.wrap("git");
        recorder.wrap("sh");
        for name in ["claude", "xdg-open", "open"] {
            recorder.stand_in(name, "");
        }
        recorder
    }

    /// The only folder on the `PATH` of the program under test.
    pub fn search_path(&self) -> OsString {
        self.folder.path().join("programs").into()
    }

    /// Records the calls of an installed program and then runs it.
    pub fn wrap(&self, name: &str) {
        let real = std::env::split_paths(&inherited_path())
            .map(|folder| folder.join(name))
            .find(|path| path.is_file())
            .unwrap();
        self.program(name, &format!("exec '{}' \"$@\"", real.display()));
    }

    /// Records the calls of a program that only prints `output`.
    pub fn stand_in(&self, name: &str, output: &str) {
        self.program(name, &format!("printf '%s' '{output}'"));
    }

    fn program(&self, name: &str, then: &str) {
        // Every call has its own file, so that parallel calls cannot mix. `ln` fails when the
        // number is taken, which gives the files the order in which the calls were recorded.
        let script = format!(
            r#"#!/bin/sh
records='{}'
pending="$records/pending.$$"
printf '%s\0' "$#" {name} "$PPID" "$PWD" "$@" >"$pending"
keep() {{
    set -- "$records"/[0-9]*
    number=$#
    until /bin/ln "$pending" "$records/$number" 2>/dev/null; do
        number=$((number + 1))
        [ "$number" -lt 10000 ] || exit 99
    done
}}
keep
/bin/rm "$pending"
{then}
"#,
            self.records().display()
        );
        let path = self.folder.path().join("programs").join(name);
        write_file(&path, script.as_bytes(), "755");
    }

    fn records(&self) -> PathBuf {
        self.folder.path().join("calls")
    }

    /// The value of `ARGANI_TEST_RUNNER_LOG` for the binary under test.
    pub fn runner_log(&self) -> PathBuf {
        self.folder.path().join("runner.jsonl")
    }

    /// What the wrappers saw, then what the `runner` module reported.
    pub fn calls(&self) -> Vec<Call> {
        let mut calls: Vec<Call> = (1..)
            .map_while(
                |number: u32| match fs::read(self.records().join(number.to_string())) {
                    Ok(bytes) => Some(parse(&String::from_utf8_lossy(&bytes))),
                    Err(error) if error.kind() == ErrorKind::NotFound => None,
                    Err(error) => panic!("cannot read the record of a call: {error}"),
                },
            )
            .collect();
        let log = match fs::read_to_string(self.runner_log()) {
            Ok(log) => log,
            Err(error) if error.kind() == ErrorKind::NotFound => String::new(),
            Err(error) => panic!("cannot read the log of the runner: {error}"),
        };
        calls.extend(log.lines().map(parse_runner_line));
        calls
    }
}

fn parse_runner_line(line: &str) -> Call {
    let entry: serde_json::Value = serde_json::from_str(line).unwrap();
    let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
    Call {
        program: text(&entry["program"]),
        arguments: entry["arguments"]
            .as_array()
            .unwrap()
            .iter()
            .map(text)
            .collect(),
        directory: text(&entry["directory"]).into(),
        parent: entry["parent"].as_u64().unwrap().try_into().unwrap(),
    }
}

fn parse(record: &str) -> Call {
    let mut fields = record.split_terminator('\0').map(str::to_owned);
    let count: usize = fields.next().unwrap().parse().unwrap();
    let program = fields.next().unwrap();
    let parent = fields.next().unwrap().parse().unwrap();
    let directory = fields.next().unwrap().into();
    Call {
        program,
        arguments: fields.by_ref().take(count).collect(),
        directory,
        parent,
    }
}

/// One message for every call of the process `binary` that the table does not allow. What its
/// children run is recorded but not judged.
pub fn violations(calls: &[Call], binary: u32, allowed: &Allowed) -> Vec<String> {
    // A wrong number would judge nothing and look like a pass.
    assert!(
        was_started(binary),
        "process {binary} was not started by a test"
    );
    calls
        .iter()
        .filter(|call| call.parent == binary && !permitted(call, allowed))
        .map(|call| {
            let changes = Path::new(&call.program).file_name() == Some("git".as_ref())
                && call
                    .arguments
                    .iter()
                    .any(|word| CHANGING_GIT_SUBCOMMANDS.contains(&word.as_str()));
            format!(
                "'{}' in {} is not allowed{}",
                call.line(),
                call.directory.display(),
                if changes {
                    ": it changes the repository"
                } else {
                    ""
                }
            )
        })
        .collect()
}

fn permitted(call: &Call, allowed: &Allowed) -> bool {
    let program = Path::new(&call.program);
    let name = program.file_name().and_then(|name| name.to_str());
    let arguments: Vec<&str> = call.arguments.iter().map(String::as_str).collect();
    // shortcut: `sh -c` replaces itself with a single command, so that command looks like a direct
    // call and is matched by its text; drop this when the `runner` log supplies the direct calls.
    let project_command = allowed.project_commands.iter().any(|(text, directory)| {
        let shell = name == Some("sh") && arguments == ["-c", text.as_str()];
        (shell || call.line() == *text) && call.directory == *directory
    });
    project_command
        || match (name, arguments.as_slice()) {
            (Some("claude"), ["--version"]) => allowed.factory_start.is_some(),
            (Some("sh"), [launcher, "hook", "before-write"]) => allowed
                .factory_start
                .as_deref()
                .is_some_and(|expected| expected == Path::new(launcher)),
            (Some("xdg-open" | "open"), [address]) => allowed.browser && is_office_address(address),
            (Some("argani"), ["office", "serve", ..]) => true,
            (Some("argani"), ["--version"]) => program.ends_with("bin/argani"),
            _ => false,
        }
}

fn is_office_address(address: &str) -> bool {
    address
        .strip_prefix("http://127.0.0.1:")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(port, _)| port.parse::<u16>().is_ok())
}
