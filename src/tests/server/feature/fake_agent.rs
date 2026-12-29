//! The fake agent, tried against a stand-in binary that answers with the output protocol.

mod common;

use std::ffi::OsStr;
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

use common::fake_agent::{FakeAgent, Outcome, Script};
use common::process::{TestHome, inherited_path, run_within, write_file};
use common::recorder::{Allowed, Recorder};

/// Records the arguments and input of every call, answers `factory step` with the next prepared
/// file, and denies writes to `acceptance.md`. A file `on-<first>-<second>` replaces that.
const STAND_IN: &str = r#"#!/bin/sh
folder=${0%/*}
recorded=$PATH
PATH=/usr/bin:/bin
number=$(($(cat "$folder/calls" 2>/dev/null | wc -l) + 1))
cat >"$folder/input-$number"
{ for argument in "$@"; do printf '<%s>' "$argument"; done; echo; } >>"$folder/calls"
if [ -f "$folder/on-$1-$2" ]; then
    . "$folder/on-$1-$2"
    exit 0
fi
case "$1 $2" in
"factory start") cat "$folder/start.json" ;;
"factory step")
    echo >>"$folder/steps"
    cat "$folder/step-$(($(wc -l <"$folder/steps"))).json" ;;
"hook before-write")
    if grep -q acceptance.md "$folder/input-$number"; then
        echo '{"hookSpecificOutput":{"hookEventName":"PreToolUse","permissionDecision":"deny","permissionDecisionReason":"no"}}'
    fi ;;
"hook "*) ;;
*) echo '{"schemaVersion":1,"result":"ok","messages":[],"data":{}}' ;;
esac
"#;

const SESSION: &str = "00000000-0000-4000-8000-000000000001";

struct StandIn {
    folder: TempDir,
    home: TestHome,
}

impl StandIn {
    fn new() -> Self {
        let stand_in = Self {
            // Spaces show that paths reach the binary as one argument.
            folder: tempfile::Builder::new()
                .prefix("fake agent ")
                .tempdir()
                .unwrap(),
            home: TestHome::new(),
        };
        write_file(&stand_in.launcher(), STAND_IN.as_bytes(), "755");
        stand_in.answer(
            "start.json",
            &json!({"task": "WEB-1", "session": "orchestrator"}),
        );
        for folder in ["task folder", "work folder", "project folder"] {
            fs::create_dir(stand_in.path(folder)).unwrap();
        }
        stand_in
    }

    fn answer(&self, file: &str, data: &Value) {
        let envelope = json!({"schemaVersion": 1, "result": "ok", "messages": [], "data": data});
        fs::write(self.path(file), envelope.to_string()).unwrap();
    }

    /// The `data` of the successive `factory step` answers.
    fn steps(&self, steps: &[Value]) {
        for (index, data) in steps.iter().enumerate() {
            self.answer(&format!("step-{}.json", index + 1), data);
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn text_of(&self, name: &str) -> String {
        self.path(name).display().to_string()
    }

    fn launcher(&self) -> PathBuf {
        self.path("argani")
    }

    fn agent_input(&self) -> String {
        format!(
            "Task: WEB-1 Greeting\nTask folder: {}\nWorking directory: {}\n",
            self.text_of("task folder"),
            self.text_of("work folder")
        )
    }

    fn agents_step(&self, stage: &str, agent: &str, run: u64) -> Value {
        json!({"stage": stage, "kind": "agents",
            "agents": [{"run": run, "agent": agent, "input": self.agent_input()}]})
    }

    fn play(&self, script: &Script) -> Result<Outcome, String> {
        self.play_with_path(script, &inherited_path())
    }

    fn play_with_path(&self, script: &Script, search_path: &OsStr) -> Result<Outcome, String> {
        FakeAgent {
            launcher: &self.launcher(),
            home: &self.home,
            search_path,
            project: &self.path("project folder"),
        }
        .play(script, "Add a \"greeting\" for $USER")
    }

    /// Every call as its arguments and its input.
    fn calls(&self) -> Vec<(String, String)> {
        fs::read_to_string(self.path("calls"))
            .unwrap()
            .lines()
            .enumerate()
            .map(|(index, arguments)| {
                let input = self.path(&format!("input-{}", index + 1));
                (arguments.to_owned(), fs::read_to_string(input).unwrap())
            })
            .collect()
    }

    fn called(&self, arguments: &str) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|(found, _)| found.starts_with(arguments))
            .map(|(_, input)| input)
            .collect()
    }
}

fn script() -> Script {
    let path = common::repository().join("src/tests/server/fixtures/agent-script/script.json");
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

/// A script of one intake run.
fn intake(actions: Value, end: &str) -> Script {
    serde_json::from_value(json!({"until": "done", "steps": [
        {"stage": "needs-intake", "agent": "argani:intake", "actions": actions, "end": end}]}))
    .unwrap()
}

fn done() -> Value {
    json!({"stage": "done", "kind": "stop", "waitOffered": false})
}

/// A stand-in that asks for one intake run and then is done.
fn one_intake() -> StandIn {
    let stand_in = StandIn::new();
    stand_in.steps(&[
        stand_in.agents_step("needs-intake", "argani:intake", 1),
        done(),
    ]);
    stand_in
}

/// The guard of the binary itself decides the writes; the stand-in still plays the factory.
// req: FR-QAS-003 AC 4
#[test]
fn the_real_guard_refuses_the_acceptance_file_of_an_agent() {
    const ACCEPTANCE: &str = "review/round-1/acceptance.md";
    let stand_in = StandIn::new();
    let home = stand_in.home.product_home();
    fs::create_dir(&home).unwrap();
    // The event names the real path; the temporary folder of macOS is behind a link.
    let home = home.canonicalize().unwrap();
    let folder = home.join("projects/web/tasks/01-greeting");
    let task = |name: &str| folder.join(name).display().to_string();
    let time = "2026-03-01T10:00:00.000Z";
    let claim = json!({"schemaVersion": 1, "session": "orchestrator", "agentSession": SESSION,
        "claimedAt": time, "lastActivityAt": time, "hookCheckedAt": null, "waiting": false,
        "waitUntil": null, "runningAgents": [{"run": 1, "role": "intake",
            "agent": "argani:intake", "scope": null, "stage": "needs-intake", "round": null,
            "revision": 1, "model": null, "startedAt": time, "returnCount": 0,
            "write": [task("intent.md")]}]});
    let project = json!({"schemaVersion": 1, "name": "web", "prefix": "WEB",
        "paths": [stand_in.path("project folder")]});
    for (path, content) in [
        (home.join("home.json"), "{\"schemaVersion\":1}"),
        (home.join("projects/web/project.json"), &project.to_string()),
        (home.join("projects/web/claims/1.json"), &claim.to_string()),
        (folder.join("request.md"), "Add a greeting"),
        (folder.join(ACCEPTANCE), "kept"),
    ] {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }
    fs::create_dir(home.join("events")).unwrap();
    // An instrumented binary would otherwise write its profile into the project folder.
    let profile = std::env::var("LLVM_PROFILE_FILE").unwrap_or_else(|_| "/dev/null".to_owned());
    let guard = format!(
        "LLVM_PROFILE_FILE='{profile}' '{}' hook before-write <\"$folder/input-$number\"\n",
        env!("CARGO_BIN_EXE_argani")
    );
    fs::write(stand_in.path("on-hook-before-write"), guard).unwrap();
    let mut step = stand_in.agents_step("needs-intake", "argani:intake", 1);
    step["agents"][0]["input"] = json!(stand_in.agent_input().replace(
        &stand_in.text_of("task folder"),
        &folder.display().to_string()
    ));
    stand_in.steps(&[step, done()]);

    let script = intake(
        json!([
            {"write": {"path": "intent.md", "content": "# Intent\n"}},
            {"write": {"path": ACCEPTANCE, "content": "PASS\n"}},
        ]),
        "report",
    );

    let outcome = stand_in.play(&script).unwrap();

    assert_eq!(outcome.denied, [task(ACCEPTANCE)]);
    assert_eq!(fs::read_to_string(task(ACCEPTANCE)).unwrap(), "kept");
    assert_eq!(fs::read_to_string(task("intent.md")).unwrap(), "# Intent\n");
    let events: Vec<Value> = fs::read_dir(home.join("events"))
        .unwrap()
        .flat_map(|day| {
            let lines = fs::read_to_string(day.unwrap().path()).unwrap();
            let events = lines
                .lines()
                .map(|line| serde_json::from_str(line).unwrap());
            events.collect::<Vec<Value>>()
        })
        .filter(|event: &Value| event["event"] == "write-denied")
        .collect();
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0]["rule"], "binary-only");
    assert_eq!(events[0]["path"], task(ACCEPTANCE));
    assert_eq!(events[0]["callerAgent"], "argani:intake");
}

#[test]
fn a_scripted_run_calls_the_hooks_and_obeys_their_decisions() {
    let stand_in = one_intake();
    let task = |name: &str| format!("{}/{name}", stand_in.text_of("task folder"));
    fs::write(task("request.md"), "Add a greeting").unwrap();
    fs::write(task("acceptance.md"), "kept").unwrap();

    let outcome = stand_in.play(&script()).unwrap();

    assert_eq!(outcome.denied, [task("acceptance.md")]);
    assert_eq!(fs::read_to_string(task("acceptance.md")).unwrap(), "kept");
    assert_eq!(fs::read_to_string(task("intent.md")).unwrap(), "# Intent\n");
    assert_eq!(
        fs::read_to_string(stand_in.path("work folder/greeting.txt")).unwrap(),
        "hello\n"
    );

    let launcher = stand_in.text_of("argani");
    let project = stand_in.text_of("project folder");
    let transcript = stand_in.home.home().join("agent-1.jsonl");
    let hook = |event: &str, name: &str, extra: Value| {
        let mut input = json!({"session_id": SESSION, "cwd": project, "hook_event_name": name,
            "transcript_path": stand_in.home.home().join("session.jsonl")});
        for (key, value) in extra.as_object().unwrap() {
            input[key] = value.clone();
        }
        (format!("<hook><{event}>"), input)
    };
    let tool = |agent: bool, tool: &str, tool_input: Value| {
        let mut fields = json!({"tool_name": tool, "tool_input": tool_input});
        if agent {
            fields["agent_id"] = json!("agent-1");
            fields["agent_type"] = json!("argani:intake");
        }
        fields
    };
    let file_tool = |event: &str, name: &str, input: Value| {
        [
            hook(event, "PreToolUse", tool(true, name, input.clone())),
            hook("after-tool", "PostToolUse", tool(true, name, input)),
        ]
    };
    // What a shell command causes: the hook before, the call itself, the hook after.
    let shell = |agent: bool, command: String, call: &str, input: &str| {
        let fields = tool(agent, "Bash", json!({"command": command}));
        [
            hook("before-shell", "PreToolUse", fields.clone()),
            (call.to_owned(), json!(input)),
            hook("after-tool", "PostToolUse", fields),
        ]
    };
    let session = format!("--agent-session {SESSION}");
    let step = || {
        shell(
            false,
            format!("sh \"{launcher}\" factory step WEB-1 --session orchestrator {session}"),
            &format!("<factory><step><WEB-1><--session><orchestrator><--agent-session><{SESSION}>"),
            "",
        )
    };
    let request = "Add a \"greeting\" for $USER\n";
    let report = "{\"invocationFailed\":false,\"run\":1}\n";

    let mut expected = vec![hook(
        "session-start",
        "SessionStart",
        json!({"source": "startup"}),
    )];
    expected.extend(shell(
        false,
        format!(
            "sh \"{launcher}\" factory start --from-skill --project-dir \"{project}\" {session} \
             <<'ARGANI_TEXT'\n{request}ARGANI_TEXT"
        ),
        &format!(
            "<factory><start><--from-skill><--project-dir><{project}><--agent-session><{SESSION}>"
        ),
        request,
    ));
    expected.extend(step());
    expected.push(hook(
        "agent-start",
        "SubagentStart",
        json!({"agent_id": "agent-1", "agent_type": "argani:intake"}),
    ));
    expected.extend(file_tool(
        "before-read",
        "Read",
        json!({"file_path": task("request.md")}),
    ));
    expected.extend(file_tool(
        "before-write",
        "Write",
        json!({"file_path": task("intent.md"), "content": "# Intent\n"}),
    ));
    expected.push(hook(
        "before-write",
        "PreToolUse",
        tool(
            true,
            "Write",
            json!({"file_path": task("acceptance.md"), "content": "PASS\n"}),
        ),
    ));
    expected.extend(file_tool(
        "before-write",
        "Write",
        json!({"file_path": format!("{}/greeting.txt", stand_in.text_of("work folder")),
            "content": "hello\n"}),
    ));
    expected.extend(shell(
        true,
        format!("sh \"{launcher}\" check WEB-1 intent.md"),
        "<check><WEB-1><intent.md>",
        "",
    ));
    expected.extend(shell(
        true,
        format!(
            "sh \"{launcher}\" task record-acceptance WEB-1 \"two words\" \
             <<'ARGANI_INPUT'\n{{\"result\": \"PASS\"}}\nARGANI_INPUT"
        ),
        "<task><record-acceptance><WEB-1><two words>",
        "{\"result\": \"PASS\"}\n",
    ));
    expected.push(hook(
        "agent-stop",
        "SubagentStop",
        json!({"agent_id": "agent-1", "agent_type": "argani:intake",
            "agent_transcript_path": transcript,
            "last_assistant_message": "marker-of-the-last-assistant-message"}),
    ));
    expected.extend(shell(
        false,
        format!(
            "sh \"{launcher}\" factory report-run WEB-1 --session orchestrator {session} \
             <<'ARGANI_INPUT'\n{report}ARGANI_INPUT"
        ),
        &format!(
            "<factory><report-run><WEB-1><--session><orchestrator><--agent-session><{SESSION}>"
        ),
        report,
    ));
    expected.extend(step());

    // Hook input is compared as JSON, the input of a subcommand as text.
    let found: Vec<(String, Value)> = stand_in
        .calls()
        .into_iter()
        .map(|(arguments, input)| {
            let input = if arguments.starts_with("<hook>") {
                serde_json::from_str(&input).unwrap()
            } else {
                json!(input)
            };
            (arguments, input)
        })
        .collect();
    assert_eq!(found, expected);

    let lines: Vec<Value> = fs::read_to_string(transcript)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let answer = |text: &str| {
        json!({"type": "assistant", "message": {"id": "message-of-the-answer",
            "role": "assistant", "content": [{"type": "text", "text": text}],
            "usage": {"input_tokens": 10, "output_tokens": 20,
                "cache_creation_input_tokens": 30, "cache_read_input_tokens": 40}}})
    };
    assert_eq!(
        lines,
        [
            json!({"type": "user",
                "message": {"role": "user", "content": stand_in.agent_input()}}),
            answer("Working."),
            answer("marker-of-the-last-assistant-message"),
        ]
    );
}

// req: FR-QAS-003 AC 2
#[test]
fn a_stage_that_the_script_does_not_name_fails_at_once_with_the_stage() {
    let stand_in = StandIn::new();
    stand_in.steps(&[stand_in.agents_step("needs-review", "argani:reviewer", 1)]);

    let start = Instant::now();
    let error = stand_in.play(&script()).unwrap_err();

    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(error.contains("stage 'needs-review'"), "{error}");
}

#[test]
fn a_stop_at_another_stage_than_the_script_expects_is_an_error() {
    let stand_in = StandIn::new();
    stand_in.steps(&[json!({"stage": "needs-human", "kind": "stop"})]);
    let error = stand_in.play(&intake(json!([]), "report")).unwrap_err();
    assert!(error.contains("stage 'needs-human'"), "{error}");
}

#[test]
fn a_step_is_played_once() {
    let stand_in = StandIn::new();
    let step = stand_in.agents_step("needs-intake", "argani:intake", 1);
    stand_in.steps(&[step.clone(), step, done()]);
    let error = stand_in.play(&intake(json!([]), "report")).unwrap_err();
    assert!(error.contains("no step left"), "{error}");
}

#[test]
fn a_step_that_is_never_played_is_an_error() {
    let stand_in = StandIn::new();
    stand_in.steps(&[done()]);
    let error = stand_in.play(&intake(json!([]), "report")).unwrap_err();
    assert!(error.contains("never played"), "{error}");
    assert!(error.contains("needs-intake"), "{error}");
}

#[test]
fn a_step_without_agents_is_an_error() {
    let stand_in = StandIn::new();
    stand_in.steps(&[json!({"stage": "needs-intake", "kind": "agents", "agents": []})]);
    let error = stand_in.play(&intake(json!([]), "report")).unwrap_err();
    assert!(error.contains("no agent"), "{error}");
}

#[test]
fn an_agent_that_cannot_be_started_does_nothing_and_is_reported() {
    let stand_in = one_intake();
    let write = json!([{"write": {"path": "intent.md", "content": "x"}}]);
    stand_in.play(&intake(write, "invocation-failed")).unwrap();
    for event in ["agent-start", "agent-stop", "before-write"] {
        assert_eq!(
            stand_in.called(&format!("<hook><{event}>")).len(),
            0,
            "{event}"
        );
    }
    assert!(!stand_in.path("task folder/intent.md").exists());
    assert_eq!(
        stand_in.called("<factory><report-run>"),
        ["{\"invocationFailed\":true,\"run\":1}\n"]
    );
}

#[test]
fn a_run_that_stops_in_the_middle_is_not_ended_or_reported() {
    let stand_in = one_intake();
    stand_in.play(&intake(json!([]), "stop")).unwrap();
    assert_eq!(stand_in.called("<hook><agent-start>").len(), 1);
    assert_eq!(stand_in.called("<hook><agent-stop>").len(), 0);
    assert_eq!(stand_in.called("<factory><report-run>").len(), 0);
}

/// Plays one intake run with one write, with `replacement` for one subcommand of the stand-in.
fn play_with(replaced: &str, replacement: &str, actions: Value) -> Result<Outcome, String> {
    let stand_in = one_intake();
    fs::write(stand_in.path(replaced), replacement).unwrap();
    stand_in.play(&intake(actions, "report"))
}

#[test]
fn only_the_hook_output_of_the_specification_is_accepted() {
    let write = || json!([{"write": {"path": "intent.md", "content": "x"}}]);
    let decision = |event: &str, decision: &str, reason: &str| {
        format!(
            "echo '{{\"hookSpecificOutput\":{{\"hookEventName\":\"{event}\",\
             \"permissionDecision\":\"{decision}\",\"permissionDecisionReason\":\"{reason}\"}}}}'"
        )
    };
    let allow = decision("PreToolUse", "allow", "fine");
    play_with("on-hook-before-write", &allow, write()).unwrap();
    for output in [
        decision("PreToolUse", "ask", "why"),
        decision("PostToolUse", "deny", "why"),
        decision("PreToolUse", "deny", ""),
        "echo '{\"decision\":\"deny\"}'".to_owned(),
        "echo 'thread panicked' >&2".to_owned(),
        "echo not-json".to_owned(),
    ] {
        let found = play_with("on-hook-before-write", &output, write());
        assert!(found.is_err(), "{output}: {found:?}");
    }
    // Only the hooks before a tool decide, and a read is never denied.
    let found = play_with("on-hook-after-tool", &allow, write());
    assert!(found.is_err(), "{found:?}");
    fs_read_is_never_denied(&decision("PreToolUse", "deny", "no"));
}

fn fs_read_is_never_denied(deny: &str) {
    let read = json!([{"read": {"path": "request.md"}}]);
    let found = play_with("on-hook-before-read", deny, read);
    assert!(found.unwrap_err().contains("before-read"));
}

#[test]
fn the_orchestrator_takes_only_a_successful_envelope() {
    for envelope in [
        r#"{"schemaVersion":1,"result":"rejected","messages":[],"data":{}}"#,
        r#"{"schemaVersion":2,"result":"ok","messages":[],"data":{}}"#,
    ] {
        let found = play_with(
            "on-factory-report-run",
            &format!("echo '{envelope}'"),
            json!([]),
        );
        assert!(found.is_err(), "{envelope}: {found:?}");
    }
}

#[test]
fn a_program_that_does_not_end_is_stopped_with_its_children() {
    let mut command = std::process::Command::new("/bin/sh");
    command.args(["-c", "sleep 60 & wait"]);

    let start = Instant::now();
    let error = run_within(&mut command, b"", Duration::from_millis(500)).unwrap_err();

    // The child holds the output open: without the kill this takes its 60 seconds.
    assert!(start.elapsed() < Duration::from_secs(30));
    assert!(error.ends_with("did not end within 500ms"), "{error}");
}

// req: FR-QAS-003 AC 3
#[test]
fn the_fake_agent_reaches_the_binary_only_as_a_process() {
    // Without a library target, a test can import nothing of the `argani` package itself.
    let manifest = fs::read_to_string(common::repository().join("src/Cargo.toml")).unwrap();
    assert!(!manifest.lines().any(|line| line == "[lib]"));
    assert!(!common::repository().join("src/app/lib.rs").exists());
    // What is left are the library crates and source files pulled in by path.
    let helpers = common::repository().join("src/tests/server/feature/common");
    let mut checked = 0;
    for entry in fs::read_dir(helpers).unwrap() {
        let path = entry.unwrap().path();
        let source = fs::read_to_string(&path).unwrap();
        for forbidden in ["argani_", "#[path", "include!"] {
            assert!(
                !source.contains(forbidden),
                "{}: {forbidden}",
                path.display()
            );
        }
        checked += 1;
    }
    assert!(checked > 1);
}

#[test]
fn a_refused_subcommand_of_an_agent_is_recorded_and_a_fault_fails() {
    let check = || json!([{"argani": {"arguments": ["check", "WEB-1", "intent.md"]}}]);
    let answer = |result: &str, code: u8| {
        format!("echo '{{\"schemaVersion\":1,\"result\":\"{result}\",\"data\":{{}}}}'; exit {code}")
    };
    let found = play_with("on-check-WEB-1", &answer("rejected", 1), check()).unwrap();
    assert_eq!(found.rejected, ["check WEB-1 intent.md"]);
    let found = play_with("on-check-WEB-1", &answer("ok", 0), check()).unwrap();
    assert_eq!(found.rejected, Vec::<String>::new());
    for output in [
        "exit 2".to_owned(),
        "exit 4".to_owned(),
        "kill -KILL $$".to_owned(),
        "exit 0".to_owned(),
        "exit 1".to_owned(),
        "echo broken".to_owned(),
        answer("rejected", 0),
        answer("ok", 1),
        answer("rejected", 3),
    ] {
        let found = play_with("on-check-WEB-1", &output, check());
        assert!(found.is_err(), "{output}: {found:?}");
    }
}

#[test]
fn a_shell_command_that_fails_has_no_hook_after_it() {
    let stand_in = one_intake();
    let rejected = r#"echo '{"schemaVersion":1,"result":"rejected","data":{}}'; exit 1"#;
    fs::write(stand_in.path("on-check-WEB-1"), rejected).unwrap();
    let check = json!([{"argani": {"arguments": ["check", "WEB-1", "intent.md"]}}]);
    stand_in.play(&intake(check, "stop")).unwrap();
    // Only the two commands of the orchestrator before the agent have one.
    assert_eq!(stand_in.called("<hook><after-tool>").len(), 2);
}

#[test]
fn what_every_process_of_the_binary_runs_is_judged() {
    let stand_in = one_intake();
    let recorder = Recorder::new();
    let run = |program: &str| format!("PATH=$recorded; {program} >/dev/null; PATH=/usr/bin:/bin");
    let answer = r#"echo '{"schemaVersion":1,"result":"ok","data":{}}'"#;
    let start = format!("{}; cat \"$folder/start.json\"", run("claude --version"));
    for (name, script) in [
        ("on-factory-start", start),
        ("on-hook-agent-stop", run("git --version")),
        (
            "on-check-WEB-1",
            format!("{}; {answer}", run("claude --version")),
        ),
    ] {
        fs::write(stand_in.path(name), script).unwrap();
    }
    let check = json!([{"argani": {"arguments": ["check", "WEB-1", "intent.md"]}}]);

    let outcome = stand_in
        .play_with_path(&intake(check, "report"), &recorder.search_path())
        .unwrap();

    let allowed = Allowed {
        factory_start: Some(stand_in.launcher()),
        ..Allowed::default()
    };
    let found = outcome.violations(&recorder.calls(), &allowed);
    assert_eq!(found.len(), 2, "{found:?}");
    assert!(found[0].starts_with("'claude --version'"), "{found:?}");
    assert!(found[1].starts_with("'git --version'"), "{found:?}");
}
