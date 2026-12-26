//! `argani <group> <action>` as skills, Agents, and people call it, on a throwaway Argani home.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::fs;
use std::io::Write;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use clap::CommandFactory;
use serde_json::{Value, json};

// The binary has no library: the tests read its subcommands and its list from the same files.
#[allow(dead_code)]
#[path = "../../../app/cli/arguments.rs"]
mod arguments;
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
    for action in ["report-run", "split", "time-limit", "record-link"] {
        calls.push((
            vec!["factory", action, "WEB-12", "--session", SESSION],
            "{}",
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

const GROUPS: [(&str, &[&str]); 6] = [
    (
        "factory",
        &[
            "start",
            "step",
            "report-run",
            "split",
            "time-limit",
            "release",
            "record-link",
        ],
    ),
    (
        "task",
        &[
            "wait",
            "sync",
            "command",
            "approve",
            "create-snapshot",
            "open-round",
            "run-acceptance",
            "record-acceptance",
            "add-human-evidence",
            "run-handover-step",
            "report-handover-step",
            "needs-human",
        ],
    ),
    ("project", &["propose", "components", "register"]),
    ("rating", &["classify", "propose", "decide"]),
    ("office", &["stop"]),
    ("bin", &["uninstall", "path-consent"]),
];

/// The actions that the help of `group` lists.
fn commands_of(fixture: &Fixture, group: &str) -> Vec<String> {
    let heading = format!("argani {group} ");
    help(fixture, &[group, "--help"])
        .lines()
        .filter_map(|line| line.strip_prefix(&heading))
        .filter_map(|rest| rest.split(':').next()?.split_whitespace().next())
        .filter(|word| !word.starts_with(['-', '[', '<']))
        .map(str::to_owned)
        .collect()
}

// req: FR-ARC-008 AC 1
#[test]
fn lists_only_the_groups_in_the_first_level_of_help() {
    let fixture = Fixture::without_home();

    let screen = help(&fixture, &["help"]);

    let groups = [
        "factory", "task", "check", "project", "board", "rating", "hook", "office", "bin",
    ];
    let words: Vec<&str> = screen
        .split(|c: char| !c.is_ascii_alphanumeric() && c != '-')
        .collect();
    for (group, _) in GROUPS {
        for action in commands_of(&fixture, group) {
            // `propose` and the like are no group names, so no line may hold one.
            assert!(!words.contains(&action.as_str()), "{action}: {screen}");
        }
    }
    let mut listed = commands(&screen);
    assert_eq!(listed.pop(), Some("help"), "{screen}");
    assert_eq!(listed, groups, "{screen}");
    assert!(screen.contains("--version"), "{screen}");
}

// req: FR-ARC-008 AC 2, FR-TEC-007 AC 7
#[test]
fn shows_the_actions_of_one_group_and_nothing_internal() {
    let fixture = Fixture::without_home();
    for (group, actions) in GROUPS {
        let screen = help(&fixture, &[group, "--help"]);

        assert_eq!(commands_of(&fixture, group), actions, "{screen}");
        for hidden in ["serve", "--from-skill", "--revise-target"] {
            assert!(!screen.contains(hidden), "{screen}");
        }
    }
    // The events of `hook` are the values of one argument.
    let events = "[possible values: before-write, before-shell, before-read, agent-start, \
        agent-stop, after-tool, session-start]";
    let screen = help(&fixture, &["hook", "--help"]);
    assert!(screen.contains(events), "{screen}");
    for (single, argument) in [("check", "<FILE>"), ("board", "--write")] {
        let screen = help(&fixture, &[single, "--help"]);
        assert!(screen.contains(argument), "{screen}");
        assert!(!screen.contains("--from-skill"), "{screen}");
    }
    let screen = help(&fixture, &["help"]);
    assert!(!screen.contains("serve") && !screen.contains("--from-skill"));
    let version = help(&fixture, &["--version"]);
    assert!(
        version.starts_with(&format!("argani {VERSION} ")),
        "{version}"
    );
    assert_eq!(version.split_whitespace().count(), 3, "{version}");
    help(&fixture, &["hook", "--version"]);
    assert!(!fixture.home().exists());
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
    let missing = fixture.root.join("missing").display().to_string();

    for arguments in [
        &["factory", "step", "WEB-12"][..],
        &["factory", "step", "WEB-12", "--session", "ABC"],
        &["task", "sync", "WEB-12", "--agent-session", "a; echo x"],
        &["project", "components", "--project-dir", "web"],
        &["project", "components", "--project-dir", &missing],
        &["project", "components", "--project-dir", &quoted],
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
        assert_eq!(fixture.json(&["task", "sync", task], "").0, 4, "{task}");
    }
    let (exit, value) = fixture.json(&["task", "sync", "WEB-99"], "");
    assert_eq!((exit, key(&value)), (3, "task-not-found"));
    assert!(message(&value).contains("WEB-99"));
    let outside = fixture.root.display().to_string();
    let (exit, value) = fixture.json(&["task", "sync", "contact", "--dir", &outside], "");
    assert_eq!((exit, key(&value)), (3, "project-not-registered"));
    // A code names the task from anywhere.
    let code = fixture.json(&["task", "sync", "WEB-12", "--dir", &outside], "");
    assert_eq!(code.0, 4);
}

#[test]
fn answers_an_action_that_is_not_built_with_an_internal_error_and_writes_no_data() {
    let fixture = Fixture::new();
    for (arguments, input) in every_subcommand() {
        // These are built.
        if arguments == ["board"] || arguments == ["project", "register"] {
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
fn stops_waiting_for_a_pipe_that_is_not_closed() {
    let fixture = Fixture::new();
    let mut child = fixture
        .command(&["factory", "start", "--from-skill"])
        .spawn()
        .unwrap();
    let open = child.stdin.take();

    let output = child.wait_with_output().unwrap();

    drop(open);
    assert_eq!(line(&output).0, 2);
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

// req: FR-BRD-001 AC 4, FR-BRD-001 AC 6
#[test]
fn stops_every_subcommand_on_a_home_that_cannot_be_used() {
    for (content, expected) in [
        (Some("{\"schemaVersion\":2}"), "home-schema-newer"),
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

/// The board of a successful call: the projects with the codes of their tasks.
fn tasks_shown(value: &Value) -> Vec<(String, Vec<String>)> {
    let projects = value["data"]["projects"].as_array().into_iter().flatten();
    projects
        .map(|project| {
            let tasks = project["tasks"].as_array().into_iter().flatten();
            let codes = tasks.map(|task| task["code"].as_str().unwrap_or_default().to_owned());
            let name = project["name"].as_str().unwrap_or_default().to_owned();
            (name, codes.collect())
        })
        .collect()
}

/// A second project, `api`, with `API-7`.
fn with_two_projects() -> Fixture {
    let fixture = Fixture::new();
    fixture.project("api", "API", &fixture.root.join("api"));
    let task = fixture.home().join("projects/api/tasks/07-login");
    fs::create_dir_all(&task).unwrap();
    fs::write(task.join("request.md"), "Fix the login\n").unwrap();
    fixture
}

#[test]
fn shows_the_project_of_the_directory_or_every_project() {
    let fixture = with_two_projects();
    let web = ("web".to_owned(), vec!["WEB-12".to_owned()]);
    let api = ("api".to_owned(), vec!["API-7".to_owned()]);

    let (exit, one) = fixture.json(&["board"], "");
    assert_eq!((exit, tasks_shown(&one)), (0, vec![web.clone()]));

    for (arguments, text) in [
        (["board", "--all"], ""),
        (["board", "--from-skill"], "--all\n"),
    ] {
        let (exit, every) = fixture.json(&arguments, text);
        let found = tasks_shown(&every);
        assert_eq!((exit, found), (0, vec![api.clone(), web.clone()]));
    }
    let skill = fixture.json(&["board", "--from-skill"], "\n");
    assert_eq!(skill, (0, one));
    let outside = fixture.root.display().to_string();
    let (exit, value) = fixture.json(&["board", "--dir", &outside], "");
    assert_eq!((exit, key(&value)), (3, "project-not-registered"));
    assert!(message(&value).contains(&outside));
}

// req: FR-BRD-001 AC 3
#[test]
fn shows_an_empty_board_without_creating_the_home() {
    let fixture = Fixture::without_home();

    let (exit, value) = fixture.json(&["board", "--all"], "");

    assert_eq!(exit, 0);
    assert_eq!(value["data"]["projects"], json!([]));
    assert!(!fixture.home().exists());
}

// req: FR-BRD-012 AC 2
#[test]
fn leaves_every_file_as_it_is_however_often_the_board_is_shown() {
    let fixture = with_two_projects();
    let history = "{\"ts\":\"2026-03-01T09:00:00.000Z\"";
    fs::write(fixture.task().join("history.jsonl"), history).unwrap();
    let before = fixture.files();

    for _ in 0..10 {
        assert_eq!(fixture.json(&["board", "--all"], "").0, 0);
    }

    assert_eq!(fixture.files(), before);
}

#[test]
fn warns_about_the_damaged_lines_of_a_history() {
    let fixture = Fixture::new();
    let history = fixture.task().join("history.jsonl");
    fs::write(&history, "not json\n{\"ts\":\"2026").unwrap();

    let (exit, value) = fixture.json(&["board"], "");

    assert_eq!((exit, key(&value)), (0, "data-line-skipped"), "{value}");
    assert_eq!(value["messages"].as_array().map(Vec::len), Some(1));
    let shown = message(&value);
    assert!(shown.starts_with("2 "), "{shown}");
    assert!(shown.contains(&history.display().to_string()), "{shown}");
}

// req: FR-BRD-018 AC 3, FR-BRD-018 AC 4
#[test]
fn writes_the_derived_board_to_board_json_and_nothing_else() {
    let fixture = with_two_projects();
    let file = fixture.home().join("board.json");
    let stale = json!({"projects": [{"name": "web", "tasks": [
        {"code": "WEB-12", "stage": "done"}]}]});
    fs::write(&file, stale.to_string()).unwrap();
    let mut before = fixture.files();

    let (_, shown) = fixture.json(&["board", "--all"], "");
    let (exit, written) = fixture.json(&["board", "--write"], "");

    let stage = &shown["data"]["projects"][1]["tasks"][0]["stage"];
    assert_eq!(stage, "needs-intake");
    assert_eq!((exit, &written["data"]), (0, &json!({})));
    let content = fs::read(&file).unwrap();
    let found: Value = serde_json::from_slice(&content).unwrap();
    assert_eq!(found, shown["data"]);
    let mut after = fixture.files();
    before.remove(&file);
    after.remove(&file);
    assert_eq!(after, before);
}

#[test]
fn reports_a_board_that_cannot_be_written() {
    let fixture = Fixture::new();
    let file = fixture.home().join("board.json");
    fs::create_dir(&file).unwrap();

    let (exit, value) = fixture.json(&["board", "--write"], "");

    assert_eq!((exit, key(&value)), (3, "board-export-failed"), "{value}");
    assert!(message(&value).contains(&file.display().to_string()));
}

#[test]
fn shows_no_help_of_the_internal_office_server() {
    let fixture = Fixture::new();

    for arguments in [
        &["help", "office", "serve"][..],
        &["office", "serve", "--help"],
        &["office", "serve", "-h"],
    ] {
        let output = fixture.call(arguments, b"");

        assert_eq!(line(&output).0, 2, "{arguments:?}");
        assert!(!text(&output.stdout).contains("Usage:"));
    }
}

#[test]
fn ends_without_a_panic_when_standard_output_cannot_be_written() {
    let fixture = Fixture::new();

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

    let output = fixture.call(&["task", "sync", "WEB-12"], b"");

    fs::set_permissions(&events, fs::Permissions::from_mode(0o700)).unwrap();
    let (exit, value) = line(&output);
    assert_eq!((exit, key(&value)), (4, "internal-error"));
    let stderr = text(&output.stderr);
    let warning = format!("argani: the event log in {:?} cannot be written: ", events);
    assert!(stderr.contains(&warning), "{stderr}");
}

#[test]
fn creates_a_private_home_to_write_the_first_board() {
    let fixture = Fixture::without_home();

    let (exit, value) = fixture.json(&["board", "--write"], "");

    assert_eq!(exit, 0, "{value}");
    let home = fixture.home();
    let mode = fs::metadata(&home).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    for entry in ["home.json", "projects", "events", "board.json"] {
        assert!(home.join(entry).exists(), "{entry}");
    }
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

#[test]
fn tells_in_the_language_of_the_project_when_no_handover_was_saved() {
    let fixture = Fixture::without_home();
    let web = fixture.root.join("web");
    let missing = " Cara penyerahan tidak disimpan";
    let mut answers = api_answers();
    answers["language"] = json!("indonesian");

    let (_, without) = register(&fixture, &web, &answers);
    answers["handover"] = json!("none");
    let (_, with) = register(&fixture, &web, &answers);

    let texts = [without, with].map(|value| value["messages"][0]["text"].to_string());
    assert!(texts[0].contains(missing), "{}", texts[0]);
    assert!(
        texts[1].contains("Konfigurasi proyek api disimpan"),
        "{}",
        texts[1]
    );
    assert!(!texts[1].contains(missing), "{}", texts[1]);
}

/// Everything of the Argani home but its lock files.
fn data(fixture: &Fixture) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut found = fixture.files();
    found.retain(|path, _| !path.starts_with(fixture.home().join("locks")));
    found
}

#[test]
fn creates_the_home_that_the_variable_names_when_it_registers_the_first_project() {
    let mut fixture = Fixture::without_home();
    let home = fixture.root.join("h");
    fixture
        .environment
        .push(("ARGANI_HOME", home.display().to_string()));

    let (exit, value) = register(&fixture, &fixture.root.join("web"), &api_answers());

    assert_eq!((exit, key(&value)), (0, "project-saved"), "{value}");
    assert_eq!(value["data"]["project"], "api");
    let mode = fs::metadata(&home).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    let content = fs::read(home.join("home.json")).unwrap();
    let content: Value = serde_json::from_slice(&content).unwrap();
    assert_eq!(content["schemaVersion"], 1);
    assert!(home.join("projects").is_dir() && home.join("events").is_dir());
}

#[test]
fn registers_the_real_path_of_a_linked_directory_and_writes_nothing_into_it() {
    let fixture = Fixture::without_home();
    let web = fixture.root.join("web");
    fs::write(web.join("main.rs"), "fn main() {}\n").unwrap();
    let link = fixture.root.join("link-web");
    symlink(&web, &link).unwrap();
    let answers = json!({"name": "web", "prefix": "WEB", "verifyCommand": "none"});

    let (exit, value) = register(&fixture, &link, &answers);

    assert_eq!(exit, 0, "{value}");
    let saved = project_json(&fixture.home(), "web");
    assert_eq!(saved["paths"], json!([web]));
    assert_eq!(saved["name"], "web");
    let entries: Vec<_> = fs::read_dir(&web).unwrap().flatten().collect();
    assert_eq!(entries.len(), 1);
    assert_eq!(fs::read(web.join("main.rs")).unwrap(), b"fn main() {}\n");
}

#[test]
fn adds_a_directory_to_the_project_of_the_name_and_changes_no_other_key() {
    let fixture = Fixture::new();
    let old = fixture.root.join("web-old");
    fs::create_dir(&old).unwrap();
    let before = project_json(&fixture.home(), "web");

    let (exit, value) = register(&fixture, &old, &json!({"name": "web"}));

    assert_eq!(exit, 0, "{value}");
    let mut expected = before;
    expected["paths"] = json!([fixture.root.join("web"), old]);
    assert_eq!(project_json(&fixture.home(), "web"), expected);
}

#[test]
fn updates_the_keys_that_are_sent_for_a_registered_directory() {
    let fixture = Fixture::new();
    let web = fixture.root.join("web");
    let answers = json!({"name": "web", "verifyCommand": "make", "language": null});

    let (exit, value) = register(&fixture, &web, &answers);

    assert_eq!(exit, 0, "{value}");
    let expected = json!({"schemaVersion": 1, "name": "web", "prefix": "WEB",
        "paths": [web], "verifyCommand": "make"});
    assert_eq!(project_json(&fixture.home(), "web"), expected);
    // The task keeps its code, so the prefix stays.
    let renamed = json!({"name": "web", "prefix": "WBS"});
    let (exit, value) = register(&fixture, &web, &renamed);
    assert_eq!(
        (exit, key(&value)),
        (1, "project-config-invalid"),
        "{value}"
    );
    assert_eq!(project_json(&fixture.home(), "web"), expected);
}

#[test]
fn refuses_a_directory_that_holds_the_argani_home() {
    let mut fixture = Fixture::new();
    let home = fixture.home().display().to_string();
    fixture.environment.push(("ARGANI_HOME", home));
    let before = data(&fixture);

    let (exit, value) = register(&fixture, &fixture.root, &api_answers());

    assert_eq!(
        (exit, key(&value)),
        (1, "project-config-invalid"),
        "{value}"
    );
    assert!(message(&value).contains(" paths"), "{value}");
    assert_eq!(data(&fixture), before);
}

#[test]
fn refuses_answers_that_project_json_does_not_take() {
    let fixture = Fixture::new();
    let api = fixture.root.join("api");
    fs::create_dir(&api).unwrap();
    let before = data(&fixture);
    let with = |extra: &str, content: Value| {
        let mut answers = api_answers();
        answers[extra] = content;
        answers
    };

    for (answers, named) in [
        (with("verifycommand", json!("x")), "verifyCommand"),
        (with("schemaVersion", json!(1)), "schemaVersion"),
        (with("paths", json!(["/"])), "paths"),
        (json!({"prefix": "API"}), "name"),
    ] {
        let (exit, value) = register(&fixture, &api, &answers);
        assert_eq!(
            (exit, key(&value)),
            (1, "project-config-invalid"),
            "{value}"
        );
        assert!(message(&value).contains(named), "{value}");
    }
    // Every violation in one line.
    let answers = with("acLimit", json!(0));
    let mut answers = answers;
    answers["checklists"] = json!(["human"]);
    let (_, value) = register(&fixture, &api, &answers);
    let line = message(&value).lines().next().unwrap_or_default();
    assert!(line.contains("acLimit") && line.contains("; "), "{line}");
    assert!(line.contains("checklists"), "{line}");
    assert_eq!(value["messages"].as_array().map(Vec::len), Some(1));
    // A directory of another project.
    let web = fixture.root.join("web");
    let (exit, value) = register(&fixture, &web, &api_answers());
    assert_eq!((exit, key(&value)), (3, "registry-inconsistent"), "{value}");
    for input in ["[]", "not json"] {
        usage(&fixture, &["project", "register"], input);
    }
    assert_eq!(data(&fixture), before);
}

#[test]
fn takes_a_project_file_that_cannot_be_used_as_an_environment_error() {
    let fixture = Fixture::new();
    let file = fixture.home().join("projects/web/project.json");
    let content = json!({"schemaVersion": 1, "name": "web", "prefix": 7, "paths": []});
    fs::write(&file, content.to_string()).unwrap();

    let (exit, value) = register(&fixture, &fixture.root.join("web"), &json!({"name": "web"}));

    assert_eq!(
        (exit, key(&value)),
        (3, "project-config-invalid"),
        "{value}"
    );
}

#[test]
fn says_who_holds_the_registry_when_it_waits_too_long() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.home().join("locks")).unwrap();
    let file = fixture.home().join("locks/registry.lock");
    let held = fs::File::create(&file).unwrap();
    held.lock().unwrap();

    let free = fixture.root.join("free");
    fs::create_dir(&free).unwrap();

    let (exit, value) = register(&fixture, &free, &api_answers());

    assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    assert!(
        message(&value).contains(&file.display().to_string()),
        "{value}"
    );
}

#[test]
fn registers_in_a_home_that_holds_only_the_office_file() {
    let fixture = Fixture::without_home();
    fs::create_dir(fixture.home()).unwrap();
    fs::write(fixture.home().join("office.json"), "{}").unwrap();
    let before = fixture.files();
    let input = json!({"session_id": "s1", "cwd": fixture.root.join("web"),
        "tool_name": "Write",
        "tool_input": {"file_path": fixture.home().join("board.json"), "content": "x"}});

    let output = fixture.call(&["hook", "before-write"], input.to_string().as_bytes());

    assert!(text(&output.stdout).contains("\"deny\""), "{output:?}");
    assert!(!fixture.home().join("events").exists());
    assert_eq!(data(&fixture), before);
    let (exit, value) = register(&fixture, &fixture.root.join("web"), &api_answers());
    assert_eq!(exit, 0, "{value}");
    assert!(fixture.home().join("home.json").is_file());
}

#[test]
fn leaves_the_data_of_an_old_home_alone_until_it_is_renamed() {
    let fixture = Fixture::without_home();
    let events = fixture.home().join("events");
    fs::create_dir_all(&events).unwrap();
    fs::write(events.join("2025-01-01.jsonl"), "old\n").unwrap();
    let before = fixture.files();
    let web = fixture.root.join("web");

    let (exit, value) = register(&fixture, &web, &api_answers());

    assert_eq!((exit, key(&value)), (3, "home-legacy-data"), "{value}");
    assert_eq!(data(&fixture), before);
    let renamed = fixture.root.join(".argani-old");
    fs::rename(fixture.home(), &renamed).unwrap();
    let (exit, value) = register(&fixture, &web, &api_answers());
    assert_eq!(exit, 0, "{value}");
    assert!(fixture.home().join("home.json").is_file());
    let old = fs::read(renamed.join("events/2025-01-01.jsonl")).unwrap();
    assert_eq!(old, b"old\n");
    assert_eq!(fs::read_dir(&renamed).unwrap().count(), 1);
}

/// Another project, `api`, whose `project.json` holds `content`.
fn damaged_api(fixture: &Fixture, content: &str) -> PathBuf {
    fs::create_dir_all(fixture.root.join("api")).unwrap();
    fixture.project("api", "API", &fixture.root.join("api"));
    let file = fixture.home().join("projects/api/project.json");
    fs::write(&file, content).unwrap();
    file
}

#[test]
fn gives_no_directory_and_no_prefix_away_while_a_project_cannot_be_read() {
    for (content, expected) in [
        ("{", "project-config-invalid"),
        ("{\"schemaVersion\":2}", "home-schema-newer"),
    ] {
        let fixture = Fixture::new();
        let free = fixture.root.join("free");
        fs::create_dir(&free).unwrap();
        let web = fixture.root.join("web");
        // A project without tasks, whose prefix may change.
        fixture.project("doc", "DOC", &fixture.root.join("doc"));
        fs::create_dir(fixture.root.join("doc")).unwrap();
        let file = damaged_api(&fixture, content);
        let before = data(&fixture);
        let new = json!({"name": "new", "prefix": "API", "verifyCommand": "none"});
        let doc = fixture.root.join("doc");

        for (directory, answers) in [
            (&fixture.root.join("api"), new),
            (&free, json!({"name": "web"})),
            (&doc, json!({"name": "doc", "prefix": "API"})),
        ] {
            let (exit, value) = register(&fixture, directory, &answers);
            assert_eq!((exit, key(&value)), (3, expected), "{answers}: {value}");
            assert!(
                message(&value).contains(&file.display().to_string()),
                "{value}"
            );
        }
        assert_eq!(data(&fixture), before);
        let update = json!({"name": "web", "verifyCommand": "make"});
        assert_eq!(register(&fixture, &web, &update).0, 0);
    }
}

#[test]
fn says_why_the_project_of_the_name_cannot_be_read() {
    let states = [
        ("{", "project-config-invalid"),
        ("{\"name\":\"api\"}", "project-config-invalid"),
        ("{\"schemaVersion\":2}", "home-schema-newer"),
        ("", "project-config-invalid"),
    ];
    for (content, expected) in states {
        let fixture = Fixture::new();
        let file = damaged_api(&fixture, content);
        // The last state: a file that cannot be opened.
        if content.is_empty() {
            fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        }
        for answers in [api_answers(), json!({"name": "api"})] {
            let (exit, value) = register(&fixture, &fixture.root.join("api"), &answers);
            assert_eq!((exit, key(&value)), (3, expected), "{content}: {value}");
            assert!(!message(&value).contains("verifyCommand"), "{value}");
        }
    }
}

#[test]
fn refuses_a_file_as_the_directory_of_a_project() {
    let fixture = Fixture::new();
    let file = fixture.root.join("notes.txt");
    fs::write(&file, "x").unwrap();
    let before = data(&fixture);

    for answers in [api_answers(), json!({"name": "web"})] {
        let (exit, value) = register(&fixture, &file, &answers);

        assert_eq!(
            (exit, key(&value)),
            (1, "project-config-invalid"),
            "{value}"
        );
        assert!(
            message(&value).contains(&file.display().to_string()),
            "{value}"
        );
    }
    assert_eq!(data(&fixture), before);
}

#[test]
fn creates_no_home_for_a_registration_that_is_refused() {
    let fixture = Fixture::without_home();
    let web = fixture.root.join("web");
    let mut answers = api_answers();
    answers["acLimit"] = json!(0);

    for (directory, answers) in [(&web, answers), (&fixture.root, api_answers())] {
        assert_eq!(register(&fixture, directory, &answers).0, 1);

        for entry in ["home.json", "projects", "events"] {
            assert!(!fixture.home().join(entry).exists(), "{entry}");
        }
    }
}

#[test]
fn says_that_a_name_is_taken_when_a_new_directory_comes_with_answers() {
    let fixture = Fixture::new();
    let old = fixture.root.join("web-old");
    fs::create_dir(&old).unwrap();
    let before = data(&fixture);
    let answers = json!({"name": "web", "prefix": "OLD", "verifyCommand": "none"});

    let (exit, value) = register(&fixture, &old, &answers);

    assert_eq!(
        (exit, key(&value)),
        (1, "project-config-invalid"),
        "{value}"
    );
    let line = message(&value).lines().next().unwrap_or_default();
    assert!(line.contains(" name: ") && line.contains("web"), "{line}");
    assert!(!line.contains("prefix"), "{line}");
    assert_eq!(data(&fixture), before);
}

#[test]
fn names_no_missing_project_file_for_a_name_that_cannot_be_used() {
    let fixture = Fixture::new();

    for name in ["", "Not A Name"] {
        let answers = json!({"name": name, "prefix": "API", "verifyCommand": "none"});
        let (_, value) = register(&fixture, &fixture.root.join("web"), &answers);

        let projects = fixture.home().join("projects").display().to_string();
        let shown = message(&value);
        assert!(shown.contains(&projects), "{shown}");
        assert!(!shown.contains("project.json"), "{shown}");
    }
}

#[test]
fn does_not_take_a_directory_that_two_projects_claim_for_a_new_one() {
    let fixture = Fixture::new();
    let web = fixture.root.join("web");
    fixture.project("api", "API", &web);
    // Taken for a new directory, these would be refused for the name instead.
    let answers = json!({"name": "web", "verifyCommand": "make"});

    let (exit, value) = register(&fixture, &web, &answers);

    assert_eq!((exit, key(&value)), (3, "registry-inconsistent"), "{value}");
}

#[test]
fn replaces_the_board_file_as_a_whole() {
    let fixture = Fixture::new();
    let file = fixture.home().join("board.json");
    let copy = fixture.root.join("old-board.json");
    fs::write(&file, "old").unwrap();
    // The same file under another name, which a write in place would change.
    fs::hard_link(&file, &copy).unwrap();

    assert_eq!(fixture.json(&["board", "--write"], "").0, 0);

    assert_eq!(fs::read_to_string(&copy).unwrap(), "old");
    assert_ne!(fs::read_to_string(&file).unwrap(), "old");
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

    let (_, value) = fixture.json(&["task", "sync", "WEB-12", "--dir", &outside], "");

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
    assert!(!shown.contains('\u{1b}'), "{shown:?}");
    assert_eq!(shown.lines().count(), 2, "{shown:?}");
}

#[test]
fn never_panics_on_a_home_whose_path_is_not_utf_8() {
    let fixture = Fixture::new();
    fs::write(fixture.task().join("history.jsonl"), "not json\n").unwrap();
    let home = fixture.root.join(OsStr::from_bytes(b"home\xff"));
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

#[test]
fn takes_no_other_key_with_a_new_directory_of_a_project() {
    let fixture = Fixture::new();
    let old = fixture.root.join("web-old");
    fs::create_dir(&old).unwrap();
    let before = data(&fixture);

    for extra in ["verifyCommand", "acLimit"] {
        let (exit, value) = register(&fixture, &old, &json!({"name": "web", extra: "make"}));

        assert_eq!(
            (exit, key(&value)),
            (1, "project-config-invalid"),
            "{value}"
        );
        let line = message(&value).lines().next().unwrap_or_default();
        assert!(line.contains(extra), "{line}");
    }
    assert_eq!(data(&fixture), before);
}
