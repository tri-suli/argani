//! `argani hook <event>` as Claude Code calls it, on a throwaway Argani home.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};

use argani_messages::{Key, Language, cause_action, key, refusal};
use serde_json::{Value, json};

const EVENTS: [&str; 7] = [
    "before-write",
    "before-shell",
    "before-read",
    "agent-start",
    "agent-stop",
    "after-tool",
    "session-start",
];
const START: &str = "2026-03-01T10:00:00.000Z";

/// A user folder with an Argani home, a project folder, and a package whose launcher is
/// `package/native/argani`.
struct Fixture {
    _folder: tempfile::TempDir,
    root: PathBuf,
    binary: PathBuf,
    environment: Vec<(&'static str, String)>,
}

impl Fixture {
    fn without_home() -> Self {
        let folder = tempfile::tempdir_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        let root = folder.path().canonicalize().unwrap();
        let native = root.join("package/native/test-target");
        fs::create_dir_all(&native).unwrap();
        fs::create_dir_all(root.join("web/src")).unwrap();
        fs::write(root.join("package/native/argani"), "").unwrap();
        let binary = native.join("argani");
        // A link, not a copy: a copy that is still open for writing cannot be run.
        fs::hard_link(env!("CARGO_BIN_EXE_argani"), &binary).unwrap();
        Self {
            _folder: folder,
            root,
            binary,
            environment: Vec::new(),
        }
    }

    /// With `WEB-12`, in Indonesian.
    fn new() -> Self {
        let fixture = Self::without_home();
        fs::create_dir_all(fixture.task()).unwrap();
        fs::create_dir_all(fixture.home().join("events")).unwrap();
        fs::write(fixture.home().join("home.json"), "{\"schemaVersion\":1}").unwrap();
        fixture.project("{\"language\":\"indonesian\",\"prefix\":\"WEB\"}");
        fixture
    }

    fn home(&self) -> PathBuf {
        self.root.join(".argani")
    }

    fn task(&self) -> PathBuf {
        self.home().join("projects/web/tasks/12-contact")
    }

    fn file(&self, relative: &str) -> String {
        self.task().join(relative).display().to_string()
    }

    fn project(&self, content: &str) {
        fs::write(self.home().join("projects/web/project.json"), content).unwrap();
    }

    fn claim_file(&self) -> PathBuf {
        self.home().join("projects/web/claims/12.json")
    }

    fn activity_file(&self) -> PathBuf {
        self.home().join("projects/web/claims/12.activity.json")
    }

    /// Runs are `(agent, scope, outputs)`, numbered from 1.
    fn claim(&self, session: &str, runs: &[(&str, Option<&str>, &[&str])]) {
        let runs: Vec<Value> = runs
            .iter()
            .enumerate()
            .map(|(index, (agent, scope, outputs))| {
                let write: Vec<String> = outputs.iter().map(|path| self.file(path)).collect();
                json!({"run": index + 1, "role": "r", "agent": agent, "scope": scope,
                    "stage": "review", "round": 1, "revision": 1, "model": null,
                    "startedAt": START, "returnCount": 0, "write": write})
            })
            .collect();
        let claim = json!({"schemaVersion": 1, "session": "o", "agentSession": session,
            "claimedAt": START, "lastActivityAt": START, "hookCheckedAt": null,
            "waiting": false, "waitUntil": null, "runningAgents": runs});
        fs::create_dir_all(self.claim_file().parent().unwrap()).unwrap();
        fs::write(self.claim_file(), claim.to_string()).unwrap();
    }

    fn set_time(&mut self, time: &str) {
        let clock = self.root.join("clock");
        fs::write(&clock, time).unwrap();
        self.environment
            .retain(|(name, _)| *name != "ARGANI_TEST_CLOCK_FILE");
        self.environment
            .push(("ARGANI_TEST_CLOCK_FILE", clock.display().to_string()));
    }

    fn call(&self, arguments: &[&str], input: &str) -> Output {
        self.spawn(arguments, input).wait_with_output().unwrap()
    }

    /// A call that has its input and is still running.
    fn spawn(&self, arguments: &[&str], input: &str) -> Child {
        let mut child = Command::new(&self.binary)
            .args(arguments)
            .env_clear()
            // An instrumented binary would otherwise write its profile into the fixture.
            .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|path| ("LLVM_PROFILE_FILE", path)))
            .env("HOME", &self.root)
            .envs(self.environment.iter().map(|(name, value)| (name, value)))
            .current_dir(&self.root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        // A call that fails on its arguments does not read the input.
        let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
        child
    }

    /// A hook call, which always succeeds; returns standard output and standard error.
    fn hook(&self, event: &str, input: &Value) -> (String, String) {
        self.raw(event, &input.to_string())
    }

    fn raw(&self, event: &str, input: &str) -> (String, String) {
        let output = self.call(&["hook", event], input);
        assert_eq!(output.status.code(), Some(0), "{event} {input}");
        (
            String::from_utf8(output.stdout).unwrap(),
            String::from_utf8(output.stderr).unwrap(),
        )
    }

    fn input(&self, session: &str, agent: Option<&str>, tool: Value) -> Value {
        let mut input = json!({"session_id": session,
            "cwd": self.root.join("web").display().to_string()});
        if let Some(agent) = agent {
            input["agent_type"] = json!(agent);
            input["agent_id"] = json!("instance-1");
        }
        for (key, value) in tool.as_object().into_iter().flatten() {
            input[key] = value.clone();
        }
        input
    }

    fn write(&self, agent: Option<&str>, path: &str, content: &str) -> Value {
        let tool = json!({"tool_name": "Write",
            "tool_input": {"file_path": path, "content": content}});
        self.input("s1", agent, tool)
    }

    fn shell(&self, agent: Option<&str>, command: &str) -> Value {
        let tool = json!({"tool_name": "Bash", "tool_input": {"command": command}});
        self.input("s1", agent, tool)
    }

    fn read(&self, path: &str) -> Value {
        let tool = json!({"tool_name": "Read", "tool_input": {"file_path": path}});
        self.input("s1", None, tool)
    }

    /// The decision and its reason.
    fn decision(&self, event: &str, input: &Value) -> Option<(String, String)> {
        let (stdout, _) = self.hook(event, input);
        if stdout.is_empty() {
            return None;
        }
        let answer: Value = serde_json::from_str(&stdout).unwrap();
        let output = &answer["hookSpecificOutput"];
        assert_eq!(output["hookEventName"], "PreToolUse");
        let text = |key: &str| output[key].as_str().unwrap().to_owned();
        Some((text("permissionDecision"), text("permissionDecisionReason")))
    }

    fn events(&self) -> Vec<Value> {
        let folder = self.home().join("events");
        let Ok(entries) = fs::read_dir(folder) else {
            return Vec::new();
        };
        let mut paths: Vec<PathBuf> = entries.map(|entry| entry.unwrap().path()).collect();
        paths.sort();
        paths
            .iter()
            .flat_map(|path| {
                let text = fs::read_to_string(path).unwrap();
                let lines: Vec<Value> = text
                    .lines()
                    .filter_map(|line| serde_json::from_str(line).ok())
                    .collect();
                lines
            })
            .collect()
    }

    fn named(&self, name: &str) -> Vec<Value> {
        let mut events = self.events();
        events.retain(|event| event["event"] == name);
        events
    }

    /// Every file below the fixture with its content, without the package.
    fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        fn visit(folder: &Path, files: &mut Vec<(PathBuf, Vec<u8>)>) {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    if !path.ends_with("package") {
                        visit(&path, files);
                    }
                    files.push((path, Vec::new()));
                } else {
                    let content = fs::read(&path).unwrap();
                    files.push((path, content));
                }
            }
        }
        let mut files = Vec::new();
        visit(&self.root, &mut files);
        files.sort();
        files
    }

    /// One input of every event that writes into the home, or names it.
    fn every_event(&self) -> Vec<(&'static str, Value)> {
        let agent = Some("argani:builder");
        let inside = self.file("build.md");
        vec![
            ("before-write", self.write(agent, &inside, "x")),
            ("before-shell", self.shell(agent, "cat ~/.argani/home.json")),
            ("before-read", self.read(&inside)),
            ("agent-start", self.input("s1", agent, json!({}))),
            ("agent-stop", self.input("s1", agent, json!({}))),
            (
                "after-tool",
                self.input("s1", None, json!({"tool_name": "Bash"})),
            ),
            ("session-start", self.input("s1", None, json!({}))),
        ]
    }
}

fn denial(found: Option<(String, String)>) -> String {
    let (decision, reason) = found.unwrap();
    assert_eq!(decision, "deny", "{reason}");
    reason
}

// req: FR-HOK-001 AC 4
#[test]
fn does_nothing_without_an_argani_home() {
    let fixture = Fixture::without_home();
    let before = fixture.files();

    for (event, input) in fixture.every_event() {
        assert_eq!(fixture.hook(event, &input).0, "", "{event}");
    }

    assert_eq!(fixture.files(), before);
}

// req: FR-HOK-001 AC 7
#[test]
fn does_nothing_with_a_home_variable_it_cannot_use() {
    let mut fixture = Fixture::without_home();
    fixture
        .environment
        .push(("ARGANI_HOME", "relative/h".to_owned()));
    let before = fixture.files();

    for (event, input) in fixture.every_event() {
        let (stdout, stderr) = fixture.hook(event, &input);
        assert_eq!(stdout, "", "{event}");
        let expected = usize::from(event != "session-start");
        assert_eq!(stderr.lines().count(), expected, "{event}: {stderr}");
    }

    assert_eq!(fixture.files(), before);
}

/// The first row of the guard tables for every actor, judged twice. The other rows are in the
/// guard corpus of the core, which cannot be given an unusable variable.
// req: NFR-HOK-004
#[test]
fn judges_an_unusable_home_variable_the_same_for_every_actor() {
    let mut fixture = Fixture::new();
    fixture
        .environment
        .push(("ARGANI_HOME", "relative/h".to_owned()));
    let agents = [
        "intake",
        "spec-writer",
        "builder",
        "reviewer",
        "verifier",
        "approver",
    ];
    let mut actors = vec![("s1", None), ("s2", None)];
    let names = agents.map(|name| format!("argani:{name}"));
    actors.extend(names.iter().map(|name| ("s1", Some(name.as_str()))));
    let spec = fixture.file("spec.md");

    for (session, agent) in actors {
        for (event, tool_name, tool_input) in [
            (
                "before-write",
                "Write",
                json!({"file_path": spec, "content": "x"}),
            ),
            (
                "before-shell",
                "Bash",
                json!({"command": "cat ~/.argani/a"}),
            ),
            ("before-read", "Read", json!({"file_path": spec})),
        ] {
            let tool = json!({"tool_name": tool_name, "tool_input": tool_input});
            let input = fixture.input(session, agent, tool);
            for _ in 0..2 {
                assert_eq!(
                    fixture.decision(event, &input),
                    None,
                    "{session} {agent:?} {event}"
                );
            }
        }
    }
}

// req: FR-HOK-001 AC 6, FR-BRD-001 AC 5, FR-BRD-001 AC 7
#[test]
fn refuses_only_writes_into_a_home_that_must_not_be_written() {
    for (home_file, only_office) in [
        (Some("{\"schemaVersion\":2}"), false),
        (Some("{"), false),
        (Some("{}"), false),
        (Some("{\"schemaVersion\":0}"), false),
        (None, false),
        (None, true),
    ] {
        let fixture = Fixture::new();
        if only_office {
            fs::remove_dir_all(fixture.home()).unwrap();
            fs::create_dir_all(fixture.home()).unwrap();
            fs::write(fixture.home().join("office.json"), "{}").unwrap();
        }
        match home_file {
            Some(content) => fs::write(fixture.home().join("home.json"), content).unwrap(),
            None if only_office => {}
            None => fs::remove_file(fixture.home().join("home.json")).unwrap(),
        }
        let before = fixture.files();
        let agent = Some("argani:builder");

        for (event, input) in fixture.every_event() {
            if event != "before-write" && event != "before-shell" {
                assert_eq!(fixture.hook(event, &input).0, "", "{event}");
            }
        }
        let outside = fixture.write(agent, "src/a.rs", "x");
        assert_eq!(fixture.decision("before-write", &outside), None);
        let path = fixture.file("build.md");
        let inside = fixture.write(agent, &path, "x");
        let reason = denial(fixture.decision("before-write", &inside));
        let texts = |key, values: &[_]| cause_action(Language::En, key, values).unwrap();
        let (rule, allowed) = texts(key::WRITE_DENIED_BINARY_ONLY, &[]);
        let values = [("path", &*path), ("rule", &*rule), ("allowed", &*allowed)];
        let (cause, action) = texts(key::WRITE_DENIED, &values);
        assert_eq!(reason, format!("{cause}\n{action}"));

        assert_eq!(fixture.files(), before, "{home_file:?} {only_office}");
    }
}

// req: FR-HOK-001 AC 5, FR-HOK-017 AC 10
#[test]
fn gives_no_decision_for_an_input_it_cannot_read() {
    for (broken, session) in [
        (
            "{\"session_id\": \"s9\", \"tool_input\": {\"file_path\": \"~/.argani/projects/",
            Some("s9"),
        ),
        ("{\"tool_input\": ~/.argani/projects/", None),
        ("{\"tool_input\": {", None),
        ("{\"session_id\":\"s9\",\"cwd\":\"/\"}", Some("s9")),
        ("[]", None),
    ] {
        for event in &EVENTS[..6] {
            let fixture = Fixture::new();
            if *event == "after-tool" && !broken.ends_with('/') {
                // Nothing of the input is required for this event.
                continue;
            }
            let (stdout, stderr) = fixture.raw(event, broken);

            assert_eq!(stdout, "", "{event}");
            assert!(stderr.starts_with("argani hook: "), "{stderr}");
            let errors = fixture.named("hook-error");
            assert_eq!(errors.len(), 1, "{event}: {broken}");
            assert_eq!(errors[0]["hookEvent"], *event);
            let part = if event.starts_with("before-") {
                "guard"
            } else {
                "recorder"
            };
            assert_eq!(errors[0]["part"], part, "{event}");
            assert_eq!(errors[0]["session"].as_str(), session);
            assert!(!errors[0].to_string().contains(".argani"));
        }
    }
}

// req: FR-HOK-001 AC 8, FR-ARC-012 AC 5
#[test]
fn hands_the_session_to_later_commands_and_records_nothing() {
    let mut fixture = Fixture::new();
    let env_file = fixture.root.join("env");
    fs::write(&env_file, "").unwrap();
    fixture
        .environment
        .push(("CLAUDE_ENV_FILE", env_file.display().to_string()));

    let start = fixture.input("abc-123", None, json!({}));
    assert_eq!(
        fixture.hook("session-start", &start),
        (String::new(), String::new())
    );
    let written = "export ARGANI_AGENT_SESSION=abc-123\n";
    assert_eq!(fs::read_to_string(&env_file).unwrap(), written);
    let before = fixture.files();

    for input in [
        fixture.input("a; echo x", None, json!({})).to_string(),
        "{".to_owned(),
    ] {
        let (stdout, stderr) = fixture.raw("session-start", &input);
        assert_eq!(
            (stdout.as_str(), stderr.lines().count()),
            ("", 1),
            "{stderr}"
        );
    }
    assert_eq!(fixture.files(), before);
}

// req: FR-HOK-001 AC 9, FR-ARC-012 AC 4
#[test]
fn never_exits_with_two() {
    let fixture = Fixture::new();

    for arguments in [
        &["hook", "tidak-ada"][..],
        &["hook", "before-write", "--agent", "claude-code"],
        &["hook"],
    ] {
        let output = fixture.call(arguments, "{}");
        assert_eq!(output.status.code(), Some(1), "{arguments:?}");
        assert!(output.stdout.is_empty());
        let stderr = String::from_utf8(output.stderr).unwrap();
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
    }
    assert_eq!(fixture.call(&["hook", "--help"], "").status.code(), Some(0));
    assert!(fixture.events().is_empty());
}

// req: FR-HOK-002 AC 1
#[test]
fn leaves_the_project_alone_and_records_no_refusal() {
    let fixture = Fixture::new();
    let reviewer = fixture.write(Some("argani:reviewer"), "src/app.rs", "x");
    let main = fixture.write(None, ".github/workflows/ci.yml", "x");

    assert_eq!(fixture.decision("before-write", &reviewer), None);
    assert_eq!(fixture.decision("before-write", &main), None);
    assert!(fixture.events().is_empty());
}

// req: FR-HOK-007 AC 1, FR-ARC-012 AC 6, FR-HOK-018 AC 2
#[test]
fn permits_lawful_writes_reads_and_launcher_calls_explicitly() {
    let fixture = Fixture::new();
    let review = "review/round-1/review-code.md";
    fixture.claim("s1", &[("argani:reviewer", Some("code"), &[review])]);
    let reviewer = Some("argani:reviewer");
    let allowed =
        |event: &str, input: &Value| fixture.decision(event, input).map(|(decision, _)| decision);
    let allow = Some("allow".to_owned());

    let lawful = fixture.write(reviewer, &fixture.file(review), "PASS");
    assert_eq!(allowed("before-write", &lawful), allow);
    assert_eq!(
        allowed("before-write", &fixture.write(reviewer, "src/a", "x")),
        None
    );

    let launcher = fixture.root.join("package/native/argani");
    let call = format!("sh \"{}\" check WEB-12 spec.md", launcher.display());
    assert_eq!(allowed("before-shell", &fixture.shell(None, &call)), allow);
    assert_eq!(
        allowed("before-shell", &fixture.shell(None, "npm test")),
        None
    );

    assert_eq!(
        allowed("before-read", &fixture.read(&fixture.file("spec.md"))),
        allow
    );
    for path in [
        fixture.home().join("home.json"),
        fixture.root.join("web/src/a"),
        fixture.task().join("../../../project.json"),
        fixture
            .home()
            .join("projects/web/tasks/.12-contact/spec.md"),
    ] {
        let read = fixture.read(&path.display().to_string());
        assert_eq!(allowed("before-read", &read), None, "{}", path.display());
    }
    let link = fixture.task().join("outside");
    std::os::unix::fs::symlink(fixture.root.join("web"), &link).unwrap();
    let through = fixture.read(&fixture.file("outside/src/a"));
    assert_eq!(allowed("before-read", &through), None);
    assert!(fixture.events().is_empty());
    assert!(!fixture.activity_file().exists());
}

// req: FR-HOK-009 AC 1, FR-HOK-003 AC 7, FR-ARC-012 AC 1
#[test]
fn refuses_in_the_language_of_the_project_and_records_it() {
    let fixture = Fixture::new();
    let review = "review/round-1/review-code.md";
    fixture.claim("s1", &[("argani:reviewer", None, &[review])]);

    let input = fixture.write(Some("argani:reviewer"), &fixture.file("intent.md"), "x");
    let reason = denial(fixture.decision("before-write", &input));

    assert!(reason.starts_with("Tulisan ke "), "{reason}");
    assert!(reason.contains(&fixture.file(review)), "{reason}");
    assert_eq!(reason.lines().count(), 2);
    let events = fixture.named("write-denied");
    assert_eq!(events.len(), 1);
    let event = &events[0];
    for (key, value) in [
        ("rule", "not-your-output"),
        ("tool", "write"),
        ("source", "hook"),
        ("session", "s1"),
        ("project", "web"),
        ("task", "WEB-12"),
        ("callerAgent", "argani:reviewer"),
        ("callerInstance", "instance-1"),
        ("path", &fixture.file("intent.md")),
    ] {
        assert_eq!(event[key], value, "{key}");
    }
}

// req: FR-HOK-009 AC 2
#[test]
fn says_that_a_run_without_outputs_writes_no_file() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[("argani:verifier", None, &[])]);

    let input = fixture.write(Some("argani:verifier"), &fixture.file("build.md"), "x");
    let reason = denial(fixture.decision("before-write", &input));

    assert!(
        reason.contains("Jalan ini tidak menulis berkas folder task"),
        "{reason}"
    );
}

// req: FR-HOK-009 AC 4
#[test]
fn falls_back_to_english() {
    let fixture = Fixture::new();
    let input = fixture.write(None, &fixture.file("spec.md"), "x");

    for content in ["{}", "{\"language\":\"german\"}", "{"] {
        fixture.project(content);
        let reason = denial(fixture.decision("before-write", &input));
        assert!(reason.starts_with("Writing "), "{content}: {reason}");
    }
    let rules: Vec<Value> = fixture.named("write-denied");
    assert!(rules.iter().all(|event| event["rule"] == "no-agent-run"));
    assert_eq!(rules.len(), 3);
}

#[test]
fn names_the_task_of_a_refused_shell_command() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[]);
    for user_home in ["~", "$HOME", "${HOME}"] {
        let command = format!("cat {user_home}/.argani/projects/web/tasks/12-contact/spec.md");

        let reason = denial(fixture.decision("before-shell", &fixture.shell(None, &command)));

        assert!(
            reason.starts_with(&format!("Tulisan ke {user_home}/.argani/")),
            "{reason}"
        );
        let events = fixture.named("write-denied");
        let event = events.last().expect("a refusal was recorded");
        assert_eq!(event["tool"], "shell");
        assert_eq!(event["rule"], "shell-touches-home");
        assert_eq!(event["task"], "WEB-12");
        assert_eq!(event["callerAgent"], Value::Null);
    }
}

// req: FR-HOK-017 AC 2, FR-TEC-007 AC 16, FR-TEC-007 AC 21
#[test]
fn speaks_to_the_human_in_two_languages_and_to_the_model_in_english() {
    let fixture = Fixture::new();
    let marked = "argani factory start --from-skill <<'ARGANI_TEXT'\na\nARGANI_TEXT\nid";

    let reason = denial(fixture.decision("before-shell", &fixture.shell(None, marked)));
    let lines: Vec<&str> = reason.lines().collect();
    assert_eq!(lines.len(), 4, "{reason}");
    assert!(lines[0].starts_with("Ditolak: ") && lines[1].starts_with("Langkah berikut: "));
    assert!(lines[2].starts_with("Refused: ") && lines[3].starts_with("Next step: "));
    assert!(reason.contains("ARGANI_TEXT") && !reason.contains('{'));
    let shown = |language, key: Key| refusal(language, key, &[("marker", "ARGANI_TEXT")]).unwrap();
    let marker_line = key::HOOK_TEXT_MARKER_LINE;
    let english = shown(Language::En, marker_line);
    assert_eq!(
        reason,
        format!("{}\n{english}", shown(Language::Id, marker_line))
    );

    let malformed = "argani factory start --from-skill <<ARGANI_TEXT\na\nARGANI_TEXT";
    let reason = denial(fixture.decision("before-shell", &fixture.shell(None, malformed)));
    assert!(reason.starts_with("Refused: ") && reason.lines().count() == 2);
    assert_eq!(reason, shown(Language::En, key::HOOK_FROM_SKILL_FORM));
    assert!(fixture.events().is_empty());
}

// req: FR-TEC-007 AC 22
#[test]
fn lets_the_text_of_a_skill_name_the_home() {
    let fixture = Fixture::new();
    let launcher = fixture.root.join("package/native/argani");
    let command = |session: &str, directory: &str| {
        let call = format!(
            "sh \"{}\" task command --from-skill --agent-session {session} --project-dir {directory}",
            launcher.display()
        );
        let text = "answer WEB-12 lihat ~/.argani/projects/web/tasks/12-x/spec.md";
        format!("{call} <<'ARGANI_TEXT'\n{text}\nARGANI_TEXT")
    };
    let web = fixture.root.join("web").display().to_string();
    let allowed = |command: String| {
        let found = fixture.decision("before-shell", &fixture.shell(None, &command));
        assert_eq!(
            found.map(|(decision, _)| decision).as_deref(),
            Some("allow"),
            "{command}"
        );
    };

    allowed(command("s1", &web));
    fixture.claim("s1", &[]);
    allowed(command("s1", &web));
    assert!(fixture.events().is_empty());

    let inside = command("s1", "~/.argani/projects/web");
    denial(fixture.decision("before-shell", &fixture.shell(None, &inside)));
    assert_eq!(
        fixture.named("write-denied")[0]["rule"],
        "shell-touches-home"
    );
}

fn transcript(fixture: &Fixture, name: &str, input: &str) -> String {
    let usage = |id: &str, input: u64| {
        json!({"type": "assistant", "message": {"id": id, "usage": {"input_tokens": input,
            "output_tokens": 2, "cache_creation_input_tokens": 3,
            "cache_read_input_tokens": 4}}})
    };
    let lines = [
        json!({"type": "user", "message": {"content": input}}),
        usage("m1", 10),
        usage("m2", 20),
        usage("m2", 20),
        json!({"type": "assistant", "message": {"id": "m3",
            "content": "secret-marker", "usage": {"input_tokens": 30, "output_tokens": -1}}}),
    ];
    let path = fixture.root.join(name);
    let text: Vec<String> = lines.iter().map(Value::to_string).collect();
    fs::write(&path, format!("not json\n{}\n", text.join("\n"))).unwrap();
    path.display().to_string()
}

fn agent_input(fixture: &Fixture, agent: &str, transcript: Option<&str>) -> Value {
    let tool = json!({"agent_transcript_path": transcript,
        "last_assistant_message": "secret-marker"});
    fixture.input("s1", Some(agent), tool)
}

// req: FR-HOK-010 AC 1, FR-HOK-010 AC 3, FR-HOK-012 AC 1, FR-HOK-011 AC 5
#[test]
fn records_one_start_and_one_stop_with_its_run_and_tokens() {
    for (agent, mode) in [
        ("argani:intake", ""),
        ("argani:spec-writer", "Mode: spec\n"),
    ] {
        let fixture = Fixture::new();
        fixture.claim("s1", &[(agent, None, &["intent.md"])]);
        let task = format!(
            "Task folder: {}\n{mode}secret-marker",
            fixture.task().display()
        );
        let path = transcript(&fixture, "agent.jsonl", &task);

        fixture.hook("agent-start", &agent_input(&fixture, agent, None));
        fixture.hook("agent-stop", &agent_input(&fixture, agent, Some(&path)));

        let start = fixture.named("agent-start");
        let stop = fixture.named("agent-stop");
        assert_eq!((start.len(), stop.len()), (1, 1));
        assert_eq!(
            (&start[0]["task"], &start[0]["run"]),
            (&json!("WEB-12"), &json!(1))
        );
        assert_eq!(
            (&stop[0]["task"], &stop[0]["run"]),
            (&json!("WEB-12"), &json!(1))
        );
        assert_eq!(stop[0]["status"], "unknown");
        assert!(stop[0]["endedAt"].is_string());
        let tokens = json!({"input": 60, "output": 4, "cacheCreation": 6, "cacheRead": 8,
            "total": 78});
        assert_eq!(stop[0]["tokens"], tokens);
        let log = serde_json::to_string(&fixture.events()).unwrap();
        assert!(!log.contains("secret-marker"), "{log}");
    }
}

#[test]
fn binds_parallel_reviewers_to_their_own_runs() {
    let fixture = Fixture::new();
    let reviewer = "argani:reviewer";
    fixture.claim(
        "s1",
        &[(reviewer, Some("code"), &[]), (reviewer, Some("ux"), &[])],
    );

    for (name, rest) in [
        ("ux", "Round: 1\nChecklist: ux /x.md"),
        ("code", "Round: 1\nChecklist: code /x.md"),
        ("unnamed", "Round: 1"),
        // No running run has criteria.
        ("criteria", "Checklist: ux\nAcceptance criteria: AC-1"),
    ] {
        let task = format!("Task folder: {}\n{rest}", fixture.task().display());
        let path = transcript(&fixture, name, &task);
        fixture.hook("agent-stop", &agent_input(&fixture, reviewer, Some(&path)));
    }

    let stops = fixture.named("agent-stop");
    let runs: Vec<&Value> = stops.iter().map(|event| &event["run"]).collect();
    assert_eq!(runs, [&json!(2), &json!(1), &Value::Null, &Value::Null]);
    assert_eq!(stops[0]["scope"], "ux");
    assert_eq!(stops[0]["round"], 1);
    assert_eq!(stops[3]["criteria"], json!(["AC-1"]));
}

// req: FR-HOK-011 AC 6
#[test]
fn leaves_the_run_open_when_it_cannot_tell() {
    let builder = "argani:builder";
    let fixture = Fixture::new();
    let task = format!("Task folder: {}\nRound: 1", fixture.task().display());
    let path = transcript(&fixture, "agent.jsonl", &task);
    // Another session holds the claim now and runs its own builder.
    fixture.claim("s2", &[(builder, None, &[])]);

    fixture.hook("agent-stop", &agent_input(&fixture, builder, Some(&path)));
    fixture.claim("s1", &[(builder, None, &[]), (builder, None, &[])]);
    fixture.hook("agent-stop", &agent_input(&fixture, builder, None));
    fixture.claim("s1", &[(builder, None, &[])]);
    fixture.hook("agent-stop", &agent_input(&fixture, builder, None));

    let stops = fixture.named("agent-stop");
    let runs: Vec<&Value> = stops.iter().map(|event| &event["run"]).collect();
    assert_eq!(runs, [&Value::Null, &Value::Null, &json!(1)]);
    assert_eq!(stops[1]["task"], Value::Null);
}

// req: FR-HOK-010 AC 2
#[test]
fn records_only_argani_agents_and_mapped_subagents() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[("web-helper", None, &[])]);

    for event in ["agent-start", "agent-stop"] {
        fixture.hook(event, &agent_input(&fixture, "Explore", Some("/missing")));
    }
    assert!(fixture.events().is_empty());

    fixture.hook("agent-stop", &agent_input(&fixture, "web-helper", None));
    let stops = fixture.named("agent-stop");
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0]["tokens"], Value::Null);
}

#[test]
fn keeps_the_stop_event_when_the_transcript_cannot_be_read() {
    let fixture = Fixture::new();

    fixture.hook(
        "agent-stop",
        &agent_input(&fixture, "argani:intake", Some("/missing")),
    );

    assert_eq!(fixture.named("hook-error")[0]["hookEvent"], "agent-stop");
    assert_eq!(fixture.named("agent-stop")[0]["tokens"], Value::Null);
}

// req: FR-HOK-010 AC 4, FR-HOK-010 AC 5, FR-HOK-010 AC 6
// req: FR-BRD-027 AC 3
#[test]
fn writes_whole_short_lines_and_touches_no_other_record() {
    let mut fixture = Fixture::new();
    fixture.set_time(START);
    let old = fixture.home().join("events/2020-01-01.jsonl");
    fs::write(&old, "{}\n").unwrap();
    fs::write(fixture.home().join("ledger.jsonl"), "ledger\n").unwrap();
    fs::write(fixture.home().join("index.db"), "index").unwrap();
    let today = fixture.home().join("events/2026-03-01.jsonl");
    fs::write(&today, "{\"cut").unwrap();
    let long = fixture.file(&format!("notes/{}", "a/".repeat(1000)));

    denial(fixture.decision("before-write", &fixture.write(None, &long, "x")));
    for (event, input) in fixture.every_event() {
        fixture.hook(event, &input);
    }

    let text = fs::read_to_string(&today).unwrap();
    assert!(text.lines().all(|line| line.len() < 4096));
    let first = &fixture.named("write-denied")[0];
    assert_eq!(first["truncated"], true);
    assert_eq!(first["path"].as_str().unwrap().len(), 1024);
    assert_eq!(fs::read_to_string(&old).unwrap(), "{}\n");
    for (name, content) in [("ledger.jsonl", "ledger\n"), ("index.db", "index")] {
        assert_eq!(
            fs::read_to_string(fixture.home().join(name)).unwrap(),
            content
        );
    }
}

// req: FR-HOK-013 AC 2, FR-HOK-005 AC 4
#[test]
fn keeps_a_held_claim_alive_at_most_once_a_minute() {
    let mut fixture = Fixture::new();
    fixture.claim("s1", &[("argani:builder", None, &["build.md"])]);
    let tool = fixture.input("s1", None, json!({"tool_name": "Bash"}));
    let mut written = Vec::new();

    for event in 0..100 {
        let at = event * 600;
        let time = format!("2026-03-01T10:01:{:02}.{:03}Z", at / 1000, at % 1000);
        fixture.set_time(&time);
        fixture.hook("after-tool", &tool);
        let content = fs::read_to_string(fixture.activity_file()).unwrap();
        if written.last() != Some(&content) {
            written.push(content);
        }
    }
    assert!((1..=2).contains(&written.len()), "{written:?}");

    // 35 minutes without an event: the claim has lapsed, the write is still lawful.
    fixture.set_time("2026-03-01T10:40:00.000Z");
    let before = fs::read_to_string(fixture.activity_file()).unwrap();
    let build = fixture.write(Some("argani:builder"), &fixture.file("build.md"), "x");
    let decision = fixture.decision("before-write", &build);
    assert_eq!(decision.map(|d| d.0), Some("allow".to_owned()));
    assert_eq!(fs::read_to_string(fixture.activity_file()).unwrap(), before);
}

// req: FR-HOK-013 AC 3, FR-HOK-013 AC 4, FR-HOK-013 AC 5, FR-HOK-013 AC 6, FR-HOK-013 AC 7
#[test]
fn never_revives_or_takes_over_a_claim() {
    let mut fixture = Fixture::new();
    fixture.set_time("2026-03-01T10:40:00.000Z");
    let tool = fixture.input("s1", None, json!({"tool_name": "Bash"}));
    let activity = |fixture: &Fixture| fs::read_to_string(fixture.activity_file()).ok();
    let run: &[(&str, Option<&str>, &[&str])] = &[("argani:builder", None, &[])];

    // Lapsed.
    fixture.claim("s1", run);
    fixture.hook("after-tool", &tool);
    assert_eq!(activity(&fixture), None);

    fixture.set_time("2026-03-01T10:10:00.000Z");
    // Taken over, without a running agent, and written by a newer version.
    fixture.claim("s2", run);
    fixture.hook("after-tool", &tool);
    fixture.claim("s1", &[]);
    fixture.hook("after-tool", &tool);
    fs::write(fixture.claim_file(), "{\"schemaVersion\":2}").unwrap();
    fixture.hook("after-tool", &tool);
    assert_eq!(activity(&fixture), None);

    // A home that must not be written.
    fixture.claim("s1", run);
    let home_file = fixture.home().join("home.json");
    fs::write(&home_file, "{\"schemaVersion\":2}").unwrap();
    fixture.hook("after-tool", &tool);
    assert_eq!(activity(&fixture), None);
    fs::write(&home_file, "{\"schemaVersion\":1}").unwrap();

    // Left over by another session ten seconds ago.
    fixture.claim("s1", run);
    let leftover = "{\"agentSession\":\"s2\",\"at\":\"2026-03-01T10:09:50.000Z\"}";
    fs::write(fixture.activity_file(), leftover).unwrap();
    fixture.hook("after-tool", &tool);
    assert!(
        activity(&fixture)
            .unwrap()
            .contains("\"agentSession\":\"s1\"")
    );
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

// req: FR-HOK-015 AC 1
#[test]
fn refuses_inside_the_home_only_when_the_guard_fails() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[("argani:builder", None, &["build.md"])]);
    set_mode(&fixture.claim_file(), 0o000);
    let builder = Some("argani:builder");

    let inside = fixture.write(builder, &fixture.file("build.md"), "x");
    let reason = denial(fixture.decision("before-write", &inside));
    let outside = fixture.write(builder, "src/a", "x");
    let free = fixture.decision("before-write", &outside);
    let after = fixture.hook("after-tool", &outside);

    set_mode(&fixture.claim_file(), 0o600);
    // The refusal is the guard's answer, and an unreadable claim makes one line, not an event.
    assert_eq!(fixture.named("hook-error").len(), 0);
    assert_eq!(after.0, "");
    assert!(after.1.starts_with("argani hook: "), "{}", after.1);
    assert_eq!(after.1.lines().count(), 1, "{}", after.1);
    assert!(reason.contains("guard Argani mengalami galat"), "{reason}");
    assert_eq!(free, None);
}

#[test]
fn records_an_error_when_the_activity_of_a_claim_cannot_be_written() {
    let mut fixture = Fixture::new();
    fixture.set_time("2026-03-01T10:10:00.000Z");
    fixture.claim("s1", &[("argani:builder", None, &["build.md"])]);
    let claims = fixture.claim_file().parent().unwrap().to_owned();
    set_mode(&claims, 0o500);
    let outside = fixture.write(Some("argani:builder"), "src/a", "x");

    let (stdout, stderr) = fixture.hook("after-tool", &outside);

    set_mode(&claims, 0o700);
    assert_eq!(
        (stdout.as_str(), stderr.lines().count()),
        ("", 1),
        "{stderr}"
    );
    let errors = fixture.named("hook-error");
    assert_eq!((errors.len(), &errors[0]["part"]), (1, &json!("recorder")));
}

// req: FR-HOK-015 AC 4
#[test]
fn goes_on_when_the_event_log_cannot_be_written() {
    let fixture = Fixture::new();
    let folder = fixture.home().join("events");
    set_mode(&folder, 0o500);

    let stop = agent_input(&fixture, "argani:intake", None);
    let (stdout, stderr) = fixture.hook("agent-stop", &stop);
    let write = fixture.write(None, &fixture.file("spec.md"), "x");
    let refused = fixture.decision("before-write", &write);

    set_mode(&folder, 0o700);
    assert_eq!(stdout, "");
    assert!(stderr.starts_with("argani hook: "), "{stderr}");
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    denial(refused);
}

fn panicking(point: &str) -> Fixture {
    let mut fixture = Fixture::new();
    fixture
        .environment
        .push(("ARGANI_TEST_PANIC_AT", point.to_owned()));
    fixture
}

/// The `hook-error` events so far, each of which must be one of a guard.
fn guard_errors(fixture: &Fixture) -> usize {
    let errors = fixture.named("hook-error");
    assert!(
        errors.iter().all(|event| event["part"] == "guard"),
        "{errors:?}"
    );
    errors.len()
}

// req: FR-HOK-015 AC 2, FR-ARC-012 AC 3
#[test]
fn turns_a_panic_into_the_decision_for_a_failure() {
    for point in ["hook-after-normalize", "core"] {
        let fixture = panicking(point);
        let inside = fixture.write(None, &fixture.file("spec.md"), "secret-marker");

        let (stdout, stderr) = fixture.hook("before-write", &inside);
        assert!(stdout.contains("guard Argani mengalami galat"), "{stdout}");
        assert_eq!(stderr.lines().count(), 1, "{stderr}");
        // The refusal tells of the failure.
        assert_eq!(guard_errors(&fixture), 0, "{point}");

        let outside = fixture.write(None, "src/secret-marker", "secret-marker");
        let (stdout, stderr) = fixture.hook("before-write", &outside);
        assert_eq!(
            (stdout.as_str(), stderr.lines().count()),
            ("", 1),
            "{stderr}"
        );
        assert_eq!(guard_errors(&fixture), 1, "{point}");
        let log = serde_json::to_string(&fixture.named("hook-error")).unwrap();
        assert!(!log.contains("secret-marker") && !stderr.contains("secret-marker"));
        assert!(fixture.named("internal-error").is_empty());
    }
    let fixture = panicking("hook-before-normalize");
    let inside = fixture.write(None, &fixture.file("spec.md"), "x");
    let (stdout, stderr) = fixture.hook("before-write", &inside);
    assert_eq!(
        (stdout.as_str(), stderr.lines().count()),
        ("", 1),
        "{stderr}"
    );
    assert_eq!(guard_errors(&fixture), 1);
}

// req: FR-HOK-015 AC 5, FR-HOK-017 AC 13, FR-HOK-018 AC 4
#[test]
fn never_permits_after_a_panic() {
    let fixture = panicking("hook-after-normalize");
    let shell = |command: &str| {
        fixture
            .decision("before-shell", &fixture.shell(None, command))
            .map(|d| d.0)
    };
    let skill = "argani x --from-skill <<'ARGANI_TEXT'\ncat ~/.argani/a\nARGANI_TEXT";

    assert_eq!(shell("cat ~/.argani/a"), Some("deny".to_owned()));
    assert_eq!(fixture.named("write-denied")[0]["rule"], "guard-error");
    assert_eq!(guard_errors(&fixture), 0);
    assert_eq!(shell("cat a"), None);
    assert_eq!(guard_errors(&fixture), 1);
    assert_eq!(shell(skill), None);
    assert_eq!(guard_errors(&fixture), 2);
    // A call that gets the permission without the panic.
    let launcher = fixture.root.join("package/native/argani");
    let call = format!("sh \"{}\" check WEB-12", launcher.display());
    assert_eq!(shell(&call), None);
    assert_eq!(guard_errors(&fixture), 3);

    let fixture = panicking("core");
    let launcher = fixture.root.join("package/native/argani");
    for (number, argument) in ["WEB-12", "~/.argani/a"].into_iter().enumerate() {
        let call = format!("sh \"{}\" check {argument}", launcher.display());
        let input = fixture.shell(None, &call);
        assert_eq!(fixture.decision("before-shell", &input), None, "{argument}");
        assert_eq!(guard_errors(&fixture), number + 1, "{argument}");
    }
    let read = fixture.read(&fixture.file("spec.md"));
    assert_eq!(fixture.decision("before-read", &read), None);
    assert_eq!(guard_errors(&fixture), 3);
}

#[test]
fn counts_every_event_of_a_run_as_activity() {
    let mut fixture = Fixture::new();
    fixture.set_time("2026-03-01T10:10:00.000Z");
    fixture.claim("s1", &[("argani:builder", None, &["build.md"])]);
    let agent = Some("argani:builder");

    for (event, input) in [
        ("before-shell", fixture.shell(agent, "ls")),
        ("before-write", fixture.write(agent, "src/a", "x")),
        ("agent-start", fixture.input("s1", agent, json!({}))),
        ("agent-stop", fixture.input("s1", agent, json!({}))),
    ] {
        let _ = fs::remove_file(fixture.activity_file());
        fixture.hook(event, &input);
        assert!(fixture.activity_file().exists(), "{event}");
    }
}

#[test]
fn judges_an_input_with_half_a_character_in_a_text() {
    let fixture = Fixture::new();
    let write = fixture.write(None, &fixture.file("spec.md"), "HALF");
    let shell = fixture.shell(None, "cat HALF ~/.argani/a");
    fixture.claim("s1", &[]);

    for (event, input) in [("before-write", write), ("before-shell", shell)] {
        let raw = input.to_string().replace("HALF", "\\ud83d");
        let (stdout, _) = fixture.raw(event, &raw);
        assert!(stdout.contains("\"deny\""), "{event}: {stdout}");
    }
}

#[path = "hook/access.rs"]
mod access;
#[path = "hook/claims.rs"]
mod claims;
#[path = "hook/events.rs"]
mod events;
#[path = "hook/legacy.rs"]
mod legacy;
#[path = "hook/nonfunctional.rs"]
mod nonfunctional;
#[path = "hook/recording.rs"]
mod recording;
