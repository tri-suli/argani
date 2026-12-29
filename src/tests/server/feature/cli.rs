//! `argani <group> <action>` as skills, Agents, and people call it, on a throwaway Argani home.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use clap::CommandFactory;
use serde_json::{Value, json};

// The binary has no library: the tests read its subcommands and its list from the same files.
#[allow(dead_code, reason = "the tests use a part of it")]
#[path = "../../../app/cli/arguments.rs"]
mod arguments;
#[path = "cli/access.rs"]
mod cli_access;
#[path = "cli/actions.rs"]
mod cli_actions;
#[path = "cli/answer.rs"]
mod cli_answer;
#[path = "cli/board.rs"]
mod cli_board;
#[path = "cli/command.rs"]
mod cli_command;
#[path = "cli/days.rs"]
mod cli_days;
#[path = "cli/entries.rs"]
mod cli_entries;
#[path = "cli/factory.rs"]
mod cli_factory;
#[path = "cli/fixtures.rs"]
mod cli_fixtures;
#[path = "cli/help.rs"]
mod cli_help;
#[path = "cli/newer.rs"]
mod cli_newer;
#[path = "cli/paths.rs"]
mod cli_paths;
#[path = "cli/project.rs"]
mod cli_project;
#[path = "cli/rounds.rs"]
mod cli_rounds;
#[path = "cli/task.rs"]
mod cli_task;
#[path = "cli/terminal.rs"]
mod cli_terminal;
#[path = "cli/warnings.rs"]
mod cli_warnings;
#[path = "../../../app/cli/pending.rs"]
mod pending;

const SESSION: &str = "0123456789abcdef0123456789abcdef";
const CLOCK: &str = "2026-03-01T10:00:00.000Z";
const VERSION: &str = env!("CARGO_PKG_VERSION");

/// A user folder with an Argani home, the project `web` with the task `WEB-12`, and a
/// temporary folder of its own.
struct Fixture {
    _folder: tempfile::TempDir,
    root: PathBuf,
    environment: Vec<(&'static str, String)>,
}

impl Fixture {
    fn without_home() -> Self {
        let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let root = folder.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("web")).unwrap();
        fs::create_dir_all(root.join("tmp")).unwrap();
        fs::write(root.join("clock"), CLOCK).unwrap();
        Self {
            _folder: folder,
            environment: vec![
                ("HOME", root.display().to_string()),
                ("TMPDIR", root.join("tmp").display().to_string()),
                (
                    "ARGANI_TEST_CLOCK_FILE",
                    root.join("clock").display().to_string(),
                ),
            ],
            root,
        }
    }

    fn new() -> Self {
        let fixture = Self::without_home();
        fs::create_dir_all(fixture.task()).unwrap();
        fs::create_dir_all(fixture.home().join("events")).unwrap();
        fs::write(fixture.home().join("home.json"), "{\"schemaVersion\":1}").unwrap();
        fixture.project("web", "WEB", &fixture.root.join("web"));
        fs::write(fixture.task().join("request.md"), "Add a contact page\n").unwrap();
        fixture
    }

    fn project(&self, name: &str, prefix: &str, directory: &Path) {
        let folder = self.home().join("projects").join(name);
        fs::create_dir_all(&folder).unwrap();
        let content = json!({"schemaVersion": 1, "name": name, "prefix": prefix,
            "paths": [directory], "language": "indonesian", "verifyCommand": "npm test"});
        fs::write(folder.join("project.json"), content.to_string()).unwrap();
    }

    fn home(&self) -> PathBuf {
        self.root.join(".argani")
    }

    fn task(&self) -> PathBuf {
        self.home().join("projects/web/tasks/12-contact")
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_argani"));
        command
            .args(arguments)
            .env_clear()
            // An instrumented binary would otherwise write its profile into the fixture.
            .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|path| ("LLVM_PROFILE_FILE", path)))
            .envs(self.environment.iter().map(|(name, value)| (name, value)))
            .current_dir(self.root.join("web"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn call(&self, arguments: &[&str], input: &[u8]) -> Output {
        let mut child = self.command(arguments).spawn().unwrap();
        // A call that reads nothing may be gone already.
        let _ = child.stdin.take().unwrap().write_all(input);
        child.wait_with_output().unwrap()
    }

    /// The exit code and the one line of JSON of a call.
    fn json(&self, arguments: &[&str], input: &str) -> (i32, Value) {
        line(&self.call(arguments, input.as_bytes()))
    }

    fn events(&self) -> Vec<Value> {
        let file = self.home().join("events/2026-03-01.jsonl");
        fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// Every file of the Argani home with its content.
    fn files(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        let mut found = BTreeMap::new();
        let mut folders = vec![self.home()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    folders.push(path);
                } else {
                    let content = fs::read(&path).unwrap_or_default();
                    found.insert(path, content);
                }
            }
        }
        found
    }
}

fn code(output: &Output) -> i32 {
    output.status.code().unwrap_or(-1)
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn line(output: &Output) -> (i32, Value) {
    let stdout = text(&output.stdout);
    assert_eq!(stdout.lines().count(), 1, "{stdout}");
    let value: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(value["schemaVersion"], 1);
    let result = [
        "ok",
        "rejected",
        "usage",
        "environment-error",
        "internal-error",
    ];
    assert_eq!(value["result"], result[code(output) as usize], "{stdout}");
    (code(output), value)
}

fn key(value: &Value) -> &str {
    value["messages"][0]["key"].as_str().unwrap_or_default()
}

fn message(value: &Value) -> &str {
    value["messages"][0]["text"].as_str().unwrap_or_default()
}

/// Asserts a `usage` answer and gives its text.
fn usage(fixture: &Fixture, arguments: &[&str], input: &str) -> String {
    let (exit, value) = fixture.json(arguments, input);
    assert_eq!((exit, key(&value)), (2, "usage"), "{arguments:?}: {value}");
    message(&value).to_owned()
}

/// Every subcommand in a form that is complete, with its standard input.
fn every_subcommand() -> Vec<(Vec<&'static str>, &'static str)> {
    let mut calls: Vec<(Vec<&str>, &str)> = vec![
        (vec!["factory", "start", "--from-skill"], "Add a page"),
        (vec!["task", "command", "--from-skill"], "cancel WEB-12"),
        (vec!["task", "approve", "WEB-12", "intent"], ""),
        (vec!["task", "record-acceptance", "WEB-12"], "{}"),
        (vec!["check", "WEB-12", "spec.md"], ""),
        (vec!["board"], ""),
        (vec!["project", "propose"], ""),
        (vec!["project", "components"], ""),
        (vec!["project", "register"], "{}"),
        (vec!["rating", "classify", "WEB-12"], "{}"),
        (vec!["rating", "propose", "WEB-12"], "{}"),
        (vec!["rating", "decide", "IMP#1"], "SHOW"),
        (vec!["office", "serve", "--port", "2300"], ""),
        (vec!["office", "--from-skill"], "--port 2300"),
        (vec!["bin", "path-consent", "yes"], ""),
    ];
    for action in ["step", "release"] {
        calls.push((vec!["factory", action, "WEB-12", "--session", SESSION], ""));
    }
    for (action, input) in [
        ("report-run", "{}"),
        (
            "split",
            r#"{"parts":[],"cannotSplit":"x","criteriaCount":14}"#,
        ),
        ("time-limit", r#"{"limit":"90m","reason":"x"}"#),
        (
            "record-link",
            r#"{"code":"WEB-7","kind":"fix","reason":"x"}"#,
        ),
    ] {
        calls.push((
            vec!["factory", action, "WEB-12", "--session", SESSION],
            input,
        ));
    }
    for action in [
        "wait",
        "create-snapshot",
        "open-round",
        "run-acceptance",
        "add-human-evidence",
        "run-handover-step",
    ] {
        calls.push((vec!["task", action, "WEB-12", "--session", SESSION], ""));
    }
    calls.push((vec!["task", "sync", "contact"], ""));
    calls.push((
        vec![
            "task",
            "report-handover-step",
            "WEB-12",
            "--session",
            SESSION,
        ],
        "{}",
    ));
    calls.push((
        vec![
            "task",
            "needs-human",
            "WEB-12",
            "agent-question",
            "--session",
            SESSION,
        ],
        "why",
    ));
    calls
}

fn help(fixture: &Fixture, arguments: &[&str]) -> String {
    let output = fixture.call(arguments, b"");
    assert_eq!(code(&output), 0, "{arguments:?}");
    text(&output.stdout)
}

/// The words that start the lines of the commands section of a help screen.
fn commands(help: &str) -> Vec<&str> {
    help.lines()
        .skip_while(|line| *line != "Commands:")
        .skip(1)
        .take_while(|line| line.starts_with("  "))
        .filter_map(|line| line.split_whitespace().next())
        .collect()
}

// req: FR-TEC-007 AC 13, FR-ARC-012 AC 4
#[test]
fn answers_wrong_arguments_with_usage_and_never_with_the_text_of_clap() {
    let fixture = Fixture::new();
    let before = fixture.files();

    for arguments in [
        &["factory", "start", "x"][..],
        &["task", "command", "x"],
        &["board", "x"],
        &["foo"],
        &["factory"],
        &["board", "--no-such-option"],
        &[],
    ] {
        let output = fixture.call(arguments, b"");
        assert_eq!(line(&output).0, 2, "{arguments:?}");
        assert_eq!(text(&output.stderr), "", "{arguments:?}");
    }
    for arguments in [
        &["help"][..],
        &["factory", "--help"],
        &["hook", "--help"],
        &["--version"],
    ] {
        help(&fixture, arguments);
    }
    for arguments in [
        &["hook", "no-such-event"][..],
        &["hook", "before-write", "--agent", "claude-code"],
    ] {
        let output = fixture.call(arguments, b"");
        assert_eq!(code(&output), 1, "{arguments:?}");
        assert_eq!(text(&output.stderr).lines().count(), 1);
        assert_eq!(output.stdout, b"");
    }
    let output = fixture.call(&["office", "--no-such-option"], b"");
    assert_eq!(code(&output), 2);
    let shown = text(&output.stdout);
    assert!(shown.starts_with("Galat: "), "{shown}");
    assert!(shown.contains("\nLangkah berikut: "), "{shown}");
    assert!(shown.contains("argani office stop"), "{shown}");
    assert_eq!(fixture.files(), before);
}

// req: FR-TEC-007 AC 17
#[test]
fn names_the_command_and_its_forms_in_usage() {
    let fixture = Fixture::new();

    let skill = usage(&fixture, &["board", "--from-skill"], "--write");
    assert!(skill.contains("/argani:board.") && skill.contains(": /argani:board [--all]."));
    for hidden in ["--write", "--dir", "--from-skill"] {
        assert!(!skill.contains(hidden), "{skill}");
    }
    let terminal = usage(&fixture, &["board", "--no-such-option"], "");
    assert!(terminal.contains("argani board."), "{terminal}");
    assert!(
        terminal.contains(": argani board [--all] [--dir <path>] [--write]."),
        "{terminal}"
    );
    let unknown = usage(&fixture, &["foo"], "");
    assert!(unknown.contains("untuk argani.") && unknown.contains("argani help"));
    for (arguments, command) in [
        (["factory", "start", "x"], "/argani:factory"),
        (["task", "command", "x"], "/argani:task"),
    ] {
        let found = usage(&fixture, &arguments, "");
        assert!(found.contains(&format!("untuk {command}.")), "{found}");
        assert!(!found.contains("argani factory start"), "{found}");
        assert!(!found.contains("argani task command"), "{found}");
        assert!(!found.contains("--from-skill"), "{found}");
    }
    assert!(
        usage(&fixture, &["factory", "start", "x"], "")
            .contains("/argani:factory [in <dir>] <deskripsi>")
    );
}

// req: FR-ARC-016 AC 7
#[test]
fn refuses_options_that_an_action_does_not_take() {
    let fixture = Fixture::new();
    let before = fixture.files();

    let step = ["factory", "step", "WEB-12", "--session", SESSION];
    usage(
        &fixture,
        &[&step[..], &["--agent", "claude-code"]].concat(),
        "",
    );
    let start = ["factory", "start", "--from-skill", "--session", SESSION];
    usage(&fixture, &start, "Add a page");

    assert_eq!(fixture.files(), before);
}

#[test]
fn refuses_values_of_options_that_are_not_valid() {
    let fixture = Fixture::new();
    let project = fixture.root.join("web").display().to_string();
    let quoted = fixture.root.join("a$b");
    fs::create_dir(&quoted).unwrap();
    let quoted = quoted.display().to_string();
    let [double, back] = ["a\"b", "a`b"].map(|name| {
        let folder = fixture.root.join(name);
        fs::create_dir(&folder).unwrap();
        folder.display().to_string()
    });
    let missing = fixture.root.join("missing").display().to_string();

    for arguments in [
        &["factory", "step", "WEB-12"][..],
        &["factory", "step", "WEB-12", "--session", "ABC"],
        &["task", "sync", "WEB-12", "--agent-session", "a; echo x"],
        &["project", "components", "--project-dir", "web"],
        &["project", "components", "--project-dir", &missing],
        &["project", "components", "--project-dir", &quoted],
        &["project", "components", "--project-dir", &double],
        &["project", "components", "--project-dir", &back],
        &["board", "--from-skill", "--write"],
        &["office", "--port", "80"],
        &["office", "--port", "2300", "stop"],
        &["office", "--from-skill", "--port", "2300"],
        &["board", "--from-skill", "--all"],
        &["factory", "start", "--from-skill", "--dir", &project],
        &["project", "propose", "--from-skill", "--dir", &project],
        &["task", "command", "--revise-target", "spec"],
    ] {
        let output = fixture.call(arguments, b"");
        assert_eq!(code(&output), 2, "{arguments:?}");
    }
    let start = [
        "factory",
        "start",
        "--from-skill",
        "--agent-session",
        "abc-123",
    ];
    let accepted = [&start[..], &["--project-dir", &project]].concat();
    assert_eq!(fixture.json(&accepted, "Add a page").0, 4);
}

#[test]
fn says_on_standard_error_that_the_session_variable_is_not_valid() {
    let mut fixture = Fixture::new();
    fixture
        .environment
        .push(("ARGANI_AGENT_SESSION", "a b".to_owned()));

    let output = fixture.call(&["task", "sync", "WEB-12"], b"");

    line(&output);
    let stderr = text(&output.stderr);
    let lines = stderr
        .lines()
        .filter(|l| l.contains("ARGANI_AGENT_SESSION"));
    assert_eq!(lines.count(), 1, "{stderr}");
}

// req: FR-ARC-024 AC 3
#[test]
fn refuses_a_path_where_check_wants_a_name() {
    let fixture = Fixture::new();
    let home = fixture.home().join("projects/web/tasks/12-contact/spec.md");
    let home = home.display().to_string();

    for file in [
        "../WEB-13/spec.md",
        "./spec.md",
        "/tmp/x/spec.md",
        "~/spec.md",
        "$X",
        "`x`",
        &home,
    ] {
        let found = usage(&fixture, &["check", "WEB-12", file], "");
        assert!(
            found.contains("argani check <task> <nama berkas>"),
            "{found}"
        );
    }
}

#[test]
fn finds_the_task_by_code_or_slug() {
    let fixture = Fixture::new();

    for task in ["web-12", "contact"] {
        assert_eq!(fixture.json(&["task", "sync", task], "").0, 0, "{task}");
    }
    let (exit, value) = fixture.json(&["task", "sync", "WEB-99"], "");
    assert_eq!((exit, key(&value)), (3, "task-not-found"));
    assert!(message(&value).contains("WEB-99"));
    let outside = fixture.root.display().to_string();
    let (exit, value) = fixture.json(&["task", "sync", "contact", "--dir", &outside], "");
    assert_eq!((exit, key(&value)), (3, "project-not-registered"));
    // A code names the task from anywhere.
    let code = fixture.json(&["task", "sync", "WEB-12", "--dir", &outside], "");
    assert_eq!(code.0, 0);
}

const BUILT: [&[&str]; 10] = [
    &["board"],
    &["check"],
    &["project", "register"],
    &["task", "sync"],
    &["task", "command"],
    &["task", "approve"],
    &["task", "create-snapshot"],
    &["factory", "split"],
    &["factory", "time-limit"],
    &["factory", "record-link"],
];

#[test]
fn answers_an_action_that_is_not_built_with_an_internal_error_and_writes_no_data() {
    let fixture = Fixture::new();
    for (arguments, input) in every_subcommand() {
        // These are built.
        if BUILT.iter().any(|built| arguments.starts_with(built)) {
            continue;
        }
        let before = fixture.files();
        let events = fixture.events().len();

        let (exit, value) = fixture.json(&arguments, input);

        assert_eq!(
            (exit, key(&value)),
            (4, "internal-error"),
            "{arguments:?}: {value}"
        );
        let added = fixture.events().split_off(events);
        assert_eq!(added.len(), 1, "{arguments:?}");
        assert_eq!(added[0]["event"], "internal-error");
        assert_eq!(added[0]["version"], VERSION);
        let name = added[0]["subcommand"].as_str().unwrap_or_default();
        assert!(message(&value).contains(name), "{value}");
        let mut after = fixture.files();
        let log = fixture.home().join("events/2026-03-01.jsonl");
        after.remove(&log);
        let mut before = before;
        before.remove(&log);
        assert_eq!(after, before, "{arguments:?}");
    }
    for arguments in [&["office"][..], &["office", "stop"], &["bin", "uninstall"]] {
        let output = fixture.call(arguments, b"");
        assert_eq!(code(&output), 4, "{arguments:?}");
        let shown = text(&output.stdout);
        assert!(shown.starts_with("Galat: ") && shown.contains("\nLangkah berikut: "));
    }
}

// req: FR-ARC-010 AC 4
#[test]
fn turns_a_panic_of_the_core_into_an_internal_error() {
    let mut fixture = Fixture::new();
    fixture
        .environment
        .push(("ARGANI_TEST_PANIC_AT", "core".to_owned()));

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!((exit, key(&value)), (4, "internal-error"));
}

// req: FR-QAS-027 AC 1
#[test]
fn keeps_the_input_out_of_everything_a_panic_leaves() {
    const MARKER: &str = "secretmarker";
    let mut fixture = Fixture::new();
    fixture
        .environment
        .push(("ARGANI_TEST_PANIC_AT", "core".to_owned()));

    let output = fixture.call(&["board", "--dir", MARKER], b"");

    let (exit, value) = line(&output);
    assert_eq!((exit, key(&value)), (4, "internal-error"));
    let events = fixture.events();
    assert_eq!(events.len(), 1);
    assert_eq!(events[0]["event"], "internal-error");
    assert_eq!(events[0]["subcommand"], "board");
    let location = events[0]["location"].as_str().unwrap_or_default();
    assert!(location.contains(".rs:"), "{location}");
    assert!(
        location.ends_with(|c: char| c.is_ascii_digit()),
        "{location}"
    );
    for trace in [
        text(&output.stdout),
        text(&output.stderr),
        events[0].to_string(),
    ] {
        assert!(!trace.contains(MARKER), "{trace}");
    }

    // In a hook: the outcomes of FR-HOK-015 AC 2, and no `internal-error`.
    let spec = fixture.task().join("spec.md").display().to_string();
    let cases = [
        ("hook-after-normalize", spec.as_str(), true),
        ("hook-after-normalize", "src/secretmarker", false),
        ("hook-before-normalize", spec.as_str(), false),
    ];
    for (point, path, denied) in cases {
        fixture.environment.pop();
        fixture
            .environment
            .push(("ARGANI_TEST_PANIC_AT", point.to_owned()));
        let input = json!({"session_id": "s1", "cwd": fixture.root.join("web"),
            "tool_name": "Write", "tool_input": {"file_path": path, "content": MARKER}});

        let output = fixture.call(&["hook", "before-write"], input.to_string().as_bytes());

        assert_eq!(code(&output), 0, "{point}");
        let stdout = text(&output.stdout);
        assert_eq!(stdout.contains("\"deny\""), denied, "{point} {stdout}");
        assert!(!text(&output.stderr).contains(MARKER), "{point}");
    }
    let events = fixture.events();
    let named = |name| events.iter().filter(|e| e["event"] == name).count();
    assert_eq!(named("internal-error"), 1);
    assert!(named("hook-error") >= 1);
    for event in events.iter().filter(|e| e["event"] == "hook-error") {
        assert!(!event["error"].to_string().contains(MARKER), "{event}");
    }
}

#[test]
fn takes_an_empty_text_of_the_human_as_usage() {
    let fixture = Fixture::new();
    let before = fixture.files();
    let start = ["factory", "start", "--from-skill"];

    for text in ["", "\n"] {
        usage(&fixture, &start, text);
    }
    for text in ["--help", "-x tes", "--write", "--dir=/etc"] {
        // Accepted as text; the action is not built yet.
        let exit = fixture.json(&start, text).0;
        assert_eq!(exit, 4, "{text}");
    }
    let mut after = fixture.files();
    after.retain(|path, _| !path.starts_with(fixture.home().join("events")));
    assert_eq!(after, before);
}

// req: FR-TEC-007 AC 11
#[test]
fn does_not_wait_for_standard_input_without_from_skill() {
    let fixture = Fixture::new();

    for arguments in [["factory", "start"], ["task", "command"]] {
        let mut child = fixture.command(&arguments).spawn().unwrap();
        let open = child.stdin.take();

        let output = child.wait_with_output().unwrap();

        drop(open);
        assert_eq!(line(&output).0, 2, "{arguments:?}");
    }
}

// req: FR-TEC-007 AC 12
#[test]
fn refuses_text_that_is_too_long_or_not_utf_8() {
    let fixture = Fixture::new();
    let before = fixture.files();
    let start = ["factory", "start", "--from-skill"];

    for input in [vec![b'a'; (1 << 20) + 1], vec![0xff, 0xfe]] {
        assert_eq!(line(&fixture.call(&start, &input)).0, 2);
    }
    assert_eq!(fixture.files(), before);
    assert_eq!(line(&fixture.call(&start, &vec![b'a'; 1 << 20])).0, 4);
}

#[test]
fn takes_only_the_words_of_a_skill_from_its_text() {
    let fixture = Fixture::new();

    for (arguments, text) in [
        (["office", "--from-skill"], "--port 80"),
        (["office", "--from-skill"], "--dir=/etc"),
        (["board", "--from-skill"], "--write"),
    ] {
        usage(&fixture, &arguments, text);
    }
    let propose = ["project", "propose", "--from-skill"];
    usage(&fixture, &propose, "--project-dir /etc");
    let stop = fixture.json(&["office", "--from-skill"], "stop");
    assert!(message(&stop.1).contains("office stop"), "{}", stop.1);
}

#[test]
fn reads_the_input_of_an_agent_from_a_file_of_the_input_folder_only() {
    let fixture = Fixture::new();
    let user = fs::metadata(&fixture.root).unwrap().uid();
    let base = fixture.root.join(format!("tmp/argani-{user}"));
    let file = base.join("input/report.json");
    let outside = fixture.root.join("report.json");
    let call = |path: &Path| {
        let path = path.display().to_string();
        let report = ["factory", "report-run", "WEB-12", "--session", SESSION];
        fixture.json(&[&report[..], &["--input-file", &path]].concat(), "ignored")
    };
    fs::write(&outside, "{}").unwrap();

    assert_eq!(call(&outside).0, 2);
    assert!(outside.is_file());
    let mode = fs::metadata(&base).map(|found| found.permissions().mode() & 0o777);
    assert_eq!(mode.ok(), Some(0o700));

    fs::write(&file, "{}").unwrap();
    assert_eq!(call(&file).0, 4);
    assert!(!file.exists());

    fs::write(&file, vec![b'a'; 2 << 20]).unwrap();
    assert_eq!(call(&file).0, 2);

    fs::write(&file, "").unwrap();
    assert_eq!(call(&file).0, 2);

    fs::write(&file, "{}").unwrap();
    fs::set_permissions(&base, fs::Permissions::from_mode(0o750)).unwrap();
    let (exit, value) = call(&file);
    assert_eq!((exit, key(&value)), (3, "io-error"), "{value}");
    assert!(message(&value).contains(&base.display().to_string()));
    assert!(file.is_file());
}

// req: FR-BRD-001 AC 4, FR-BRD-001 AC 6, FR-BRD-001 AC 7
#[test]
fn stops_every_subcommand_on_a_home_that_cannot_be_used() {
    for (content, expected) in [
        (Some("{\"schemaVersion\":2}"), "home-schema-newer"),
        (Some("{"), "home-file-invalid"),
        (Some("{}"), "home-file-invalid"),
        (Some("{\"schemaVersion\":0}"), "home-file-invalid"),
        (None, "argani-home-not-directory"),
    ] {
        let mut fixture = Fixture::new();
        let home = fixture.home().display().to_string();
        fixture.environment.push(("ARGANI_HOME", home));
        match content {
            Some(content) => fs::write(fixture.home().join("home.json"), content).unwrap(),
            None => {
                fs::remove_dir_all(fixture.home()).unwrap();
                fs::write(fixture.home(), "").unwrap();
            }
        }
        let before = fixture.files();
        for (arguments, input) in every_subcommand() {
            let (exit, value) = fixture.json(&arguments, input);
            assert_eq!((exit, key(&value)), (3, expected), "{arguments:?}: {value}");
        }
        let (exit, value) = fixture.json(&["board", "--write"], "");
        assert_eq!((exit, key(&value)), (3, expected));
        let output = fixture.call(&["office"], b"");
        assert_eq!(code(&output), 3);
        let shown = text(&output.stdout);
        let next = ["\nNext step: ", "\nLangkah berikut: "];
        assert!(next.iter().any(|label| shown.contains(label)), "{shown}");
        // These two look no further than whether the home is a folder.
        let exit = if content.is_some() { 4 } else { 3 };
        for arguments in [&["office", "stop"][..], &["bin", "uninstall"]] {
            let output = fixture.call(arguments, b"");
            assert_eq!(code(&output), exit, "{arguments:?}");
        }
        if content.is_none() {
            let (exit, value) = fixture.json(&["office", "--from-skill"], "stop");
            assert_eq!((exit, key(&value)), (3, expected));
        }
        assert_eq!(fixture.files(), before);
    }
}

// req: FR-BRD-001 AC 2
#[test]
fn refuses_an_argani_home_that_is_not_a_full_path() {
    for value in ["relative/h", "/a/../b"] {
        let mut fixture = Fixture::without_home();
        fixture.environment.push(("ARGANI_HOME", value.to_owned()));
        let exports: [(Vec<&str>, &str); 2] =
            [(vec!["board", "--write"], ""), (vec!["board", "--all"], "")];
        for (arguments, input) in every_subcommand().into_iter().chain(exports) {
            let (exit, found) = fixture.json(&arguments, input);
            assert_eq!(
                (exit, key(&found)),
                (3, "argani-home-invalid"),
                "{arguments:?}"
            );
        }
        for arguments in [&["office"][..], &["office", "stop"], &["bin", "uninstall"]] {
            let output = fixture.call(arguments, b"");
            assert_eq!(code(&output), 3, "{arguments:?}");
            assert!(text(&output.stdout).contains("ARGANI_HOME"));
        }
        assert!(!fixture.root.join("web/relative").exists());
        assert!(!fixture.home().exists());
    }
}

#[test]
fn ends_without_a_panic_when_standard_output_cannot_be_written() {
    let fixture = Fixture::new();

    // Only Linux has a device that is always full.
    #[cfg(target_os = "linux")]
    for arguments in [
        &["help"][..],
        &["--version"],
        &["office", "--help"],
        &["board"],
        &["office"],
    ] {
        let full = fs::File::options().write(true).open("/dev/full").unwrap();
        let output = fixture.command(arguments).stdout(full).output().unwrap();

        assert_eq!(code(&output), 4, "{arguments:?}");
        assert!(!text(&output.stderr).contains("panicked"), "{arguments:?}");
    }
    // A reader that has gone away.
    let (reader, writer) = std::io::pipe().unwrap();
    drop(reader);
    let output = fixture.command(&["help"]).stdout(writer).output().unwrap();
    assert_eq!(code(&output), 4);
    assert!(!text(&output.stderr).contains("panicked"));
}

#[test]
fn names_the_damaged_project_files_when_a_directory_has_no_project() {
    let fixture = Fixture::new();
    let file = fixture.home().join("projects/web/project.json");
    fs::write(&file, "{").unwrap();

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!(
        (exit, key(&value)),
        (3, "project-not-registered"),
        "{value}"
    );
    assert_eq!(value["messages"][1]["key"], "project-config-invalid");
    let line = value["messages"][1]["text"].as_str().unwrap_or_default();
    assert!(line.contains(&file.display().to_string()), "{line}");

    fs::write(&file, "{\"schemaVersion\":2}").unwrap();
    let (_, value) = fixture.json(&["board"], "");
    assert_eq!(value["messages"][1]["key"], "home-schema-newer", "{value}");
}

#[test]
fn takes_no_input_from_outside_the_folder_or_from_what_is_no_file() {
    let fixture = Fixture::new();
    let user = fs::metadata(&fixture.root).unwrap().uid();
    let folder = fixture.root.join(format!("tmp/argani-{user}/input"));
    let call = |path: &Path| {
        let path = path.display().to_string();
        let report = ["factory", "report-run", "WEB-12", "--session", SESSION];
        fixture.json(&[&report[..], &["--input-file", &path]].concat(), "")
    };
    let outside = fixture.root.join("report.json");
    fs::write(&outside, "{}").unwrap();
    // Makes the folder.
    assert_eq!(call(&outside).0, 2);

    let link = folder.join("link.json");
    symlink(&outside, &link).unwrap();
    let pipe = folder.join("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    fs::create_dir(folder.join("folder")).unwrap();
    let locked = fixture.root.join("locked");
    fs::create_dir(&locked).unwrap();
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();

    for path in [
        link.as_path(),
        &folder.join("../../../report.json"),
        &pipe,
        &folder.join("folder"),
        &fixture.root.join("missing.json"),
        &fixture.root.join("missing/report.json"),
        &locked.join("report.json"),
    ] {
        let (exit, value) = call(path);
        assert_eq!((exit, key(&value)), (2, "usage"), "{}", path.display());
    }
    assert!(outside.is_file() && link.is_symlink());
    let (exit, value) = call(&folder.join("missing.json"));
    assert_eq!((exit, key(&value)), (3, "io-error"), "{value}");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn warns_on_standard_error_when_the_event_log_cannot_be_written() {
    let fixture = Fixture::new();
    let events = fixture.home().join("events");
    fs::set_permissions(&events, fs::Permissions::from_mode(0o500)).unwrap();

    let unbuilt = ["task", "open-round", "WEB-12", "--session", SESSION];
    let output = fixture.call(&unbuilt, b"");

    fs::set_permissions(&events, fs::Permissions::from_mode(0o700)).unwrap();
    let (exit, value) = line(&output);
    assert_eq!((exit, key(&value)), (4, "internal-error"));
    let stderr = text(&output.stderr);
    let warning = format!("argani: the event log in {:?} cannot be written: ", events);
    assert!(stderr.contains(&warning), "{stderr}");
}

/// `argani project register` for `directory` with `answers`.
fn register(fixture: &Fixture, directory: &Path, answers: &Value) -> (i32, Value) {
    let directory = directory.display().to_string();
    let arguments = ["project", "register", "--dir", &directory];
    fixture.json(&arguments, &answers.to_string())
}

fn api_answers() -> Value {
    json!({"name": "api", "prefix": "API", "verifyCommand": "npm test"})
}

fn project_json(home: &Path, name: &str) -> Value {
    let file = home.join("projects").join(name).join("project.json");
    serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
}

/// Everything of the Argani home but its lock files.
fn data(fixture: &Fixture) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = fixture.files();
    found.retain(|path, _| !path.starts_with(fixture.home().join("locks")));
    found
}

#[test]
fn follows_no_link_to_the_input_folder() {
    let fixture = Fixture::new();
    let user = fs::metadata(&fixture.root).unwrap().uid();
    let elsewhere = fixture.root.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o700)).unwrap();
    let base = fixture.root.join(format!("tmp/argani-{user}"));
    symlink(&elsewhere, &base).unwrap();
    let file = base.join("input/report.json").display().to_string();
    let report = ["factory", "report-run", "WEB-12", "--session", SESSION];

    let (exit, value) = fixture.json(&[&report[..], &["--input-file", &file]].concat(), "");

    assert_eq!((exit, key(&value)), (3, "io-error"), "{value}");
    assert!(!elsewhere.join("input").exists());
}

#[test]
fn speaks_the_language_of_the_project_of_the_task() {
    let fixture = Fixture::new();
    let outside = fixture.root.display().to_string();

    let arguments = ["task", "open-round", "WEB-12", "--session", SESSION];
    let (_, value) = fixture.json(&[&arguments[..], &["--dir", &outside]].concat(), "");

    assert!(message(&value).contains("galat internal"), "{value}");
}

#[test]
fn speaks_the_language_of_the_project_of_the_directory_option() {
    let fixture = Fixture::new();
    let web = fixture.root.join("web").display().to_string();
    let joined = format!("--dir={web}");

    for arguments in [
        &["task", "sync", "WEB-99", "--dir", &web][..],
        &["check", "WEB-99", "spec.md", &joined],
        &["project", "register", "--dir", &web],
        &["board", "--dir", &web, "--no-such-option"],
    ] {
        let mut command = fixture.command(arguments);
        command.current_dir(&fixture.root);
        let mut child = command.spawn().unwrap();
        let answers = b"{\"name\":\"api\"}";
        let _ = child.stdin.take().unwrap().write_all(answers);
        let (_, value) = line(&child.wait_with_output().unwrap());

        let shown = message(&value);
        let indonesian = ["Perbaiki", "Jalankan", "Lihat", "Periksa", "Argumen"];
        assert!(
            indonesian.iter().any(|word| shown.contains(word)),
            "{shown}"
        );
    }
}

#[test]
fn keeps_the_language_of_the_directory_option_after_a_panic() {
    let mut fixture = Fixture::new();
    fixture
        .environment
        .push(("ARGANI_TEST_PANIC_AT", "core".to_owned()));
    let web = fixture.root.join("web").display().to_string();

    let mut command = fixture.command(&["board", "--dir", &web]);
    command.current_dir(&fixture.root);
    let (exit, value) = line(&command.output().unwrap());

    assert_eq!((exit, key(&value)), (4, "internal-error"));
    assert!(message(&value).contains("galat internal"), "{value}");
}

#[test]
fn sends_no_control_character_of_a_value_to_the_terminal() {
    let mut fixture = Fixture::new();
    fixture
        .environment
        .push(("ARGANI_HOME", "a\u{1b}[31m\nb".to_owned()));

    let output = fixture.call(&["office", "stop"], b"");

    assert_eq!(code(&output), 3);
    let shown = text(&output.stdout);
    let control = |c: char| c.is_control() && c != '\n';
    assert!(!shown.contains(control), "{shown:?}");
    assert_eq!(shown.lines().count(), 2, "{shown:?}");
}

// Only Linux allows a name that is not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn never_panics_on_a_home_whose_path_is_not_utf_8() {
    use std::os::unix::ffi::OsStrExt;
    let fixture = Fixture::new();
    fs::write(fixture.task().join("history.jsonl"), "not json\n").unwrap();
    let home = fixture.root.join(std::ffi::OsStr::from_bytes(b"home\xff"));
    fs::rename(fixture.home(), &home).unwrap();
    let call = |arguments: &[&str], input: &str| {
        let mut command = fixture.command(arguments);
        let mut child = command.env("ARGANI_HOME", &home).spawn().unwrap();
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        let output = child.wait_with_output().unwrap();
        assert!(!text(&output.stderr).contains("panicked"), "{arguments:?}");
        output
    };
    let answers = api_answers().to_string();

    for (arguments, input) in [
        (&["board", "--all"][..], ""),
        (&["board", "--write"], ""),
        (&["project", "register"], answers.as_str()),
        (&["task", "sync", "WEB-12"], ""),
    ] {
        let (exit, value) = line(&call(arguments, input));
        assert_eq!(
            (exit, key(&value)),
            (3, "io-error"),
            "{arguments:?}: {value}"
        );
    }
    for arguments in [["office", "stop"], ["bin", "uninstall"]] {
        let output = call(&arguments, "");
        assert_eq!(code(&output), 3, "{arguments:?}");
        let shown = text(&output.stdout);
        assert!(
            shown.contains(&fixture.root.display().to_string()),
            "{shown}"
        );
    }
    let input = json!({"session_id": "s1", "cwd": fixture.root.join("web"),
        "tool_name": "Write",
        "tool_input": {"file_path": fixture.task().join("spec.md"), "content": "x"}});
    let output = call(&["hook", "before-write"], &input.to_string());
    assert_eq!(code(&output), 0);
    assert!(!home.join("board.json").exists());
    assert!(!home.join("projects/api").exists());
}

/// Every subcommand that clap declares and a person or a skill runs, without `hook` and `help`.
fn declared() -> Vec<String> {
    let mut found = Vec::new();
    for group in arguments::Arguments::command().get_subcommands() {
        if group.get_name() == "hook" {
            continue;
        }
        // `argani office` runs by itself and also has actions.
        if !group.has_subcommands() || group.get_name() == "office" {
            found.push(group.get_name().to_owned());
        }
        for action in group.get_subcommands() {
            found.push(format!("{} {}", group.get_name(), action.get_name()));
        }
    }
    found
}

#[test]
fn lists_as_not_built_exactly_the_subcommands_that_answer_so() {
    let mut calls = every_subcommand();
    calls.push((vec!["office", "stop"], ""));
    calls.push((vec!["bin", "uninstall"], ""));
    let mut answering = BTreeSet::new();
    for name in declared() {
        let words: Vec<&str> = name.split(' ').collect();
        let (arguments, input) = calls
            .iter()
            .find(|(arguments, _)| {
                // The words of the name, followed by no other action.
                arguments.starts_with(&words)
                    && arguments
                        .get(words.len())
                        .is_none_or(|next| name != "office" || next.starts_with('-'))
            })
            .unwrap_or_else(|| panic!("no call for `{name}`"));
        let fixture = Fixture::new();

        let output = fixture.call(arguments, input.as_bytes());

        let shown = text(&output.stdout);
        assert_ne!(code(&output), 2, "{name}: {shown}");
        if code(&output) == 4 {
            answering.insert(name);
        }
    }

    let listed: BTreeSet<String> = pending::NOT_BUILT.map(str::to_owned).into();
    assert_eq!(answering, listed);
}
