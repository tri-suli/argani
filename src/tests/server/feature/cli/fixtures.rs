//! The whole fixture corpus through the binary.

use super::cli_actions::task_fixture;
use super::*;

/// Where a fixture of a folder goes in the task folder, for those that are a file of a task.
const TASK_FIXTURES: [(&str, &str); 14] = [
    ("acceptance", "review/round-1/acceptance.md"),
    ("build", "build.md"),
    ("decision", "decision.md"),
    ("history", "history.jsonl"),
    ("intent", "intent.md"),
    ("needs-human", "needs-human.md"),
    ("plan", "plan.md"),
    ("return", "returns/intent-1.md"),
    ("review", "review/round-1/review-code.md"),
    ("spec", "spec.md"),
    ("spec-check", "review/round-1/spec-check.md"),
    ("task-data", "task.json"),
    ("time-limit", "time-limit.md"),
    ("verification", "verification.md"),
];

/// Where a fixture of a folder goes in the Argani home, for the other files of the board.
const HOME_FIXTURES: [(&str, &str); 6] = [
    ("claim", "projects/web/claims/12.json"),
    ("event-log", "events/2026-03-01.jsonl"),
    ("home-file", "home.json"),
    ("ledger", "ledger.jsonl"),
    ("project-config", "projects/web/project.json"),
    ("snapshot", "projects/web/snapshot.json"),
];

/// Fixtures that are the input of a subcommand and not a file.
const COMMAND_INPUTS: [&str; 3] = ["agent-input", "answer", "command-text"];

/// Fixtures that no subcommand reads.
const NOT_INPUTS: [&str; 5] = [
    "agent-script",
    "commonmark-examples",
    "hook-event",
    "legacy-behavior",
    "message-catalog",
];

const HOOK_EVENTS: [&str; 7] = [
    "before-write",
    "before-shell",
    "before-read",
    "agent-start",
    "agent-stop",
    "after-tool",
    "session-start",
];

/// The calls that take the input of a fixture of `kind`, each with that input.
fn calls(kind: &str, content: &str) -> Vec<(Vec<&'static str>, String)> {
    let command = vec!["task", "command", "--from-skill"];
    match kind {
        "answer" => vec![(command, format!("answer WEB-12 {content}"))],
        "command-text" => vec![(command, content.to_owned())],
        "agent-input" => ["split", "time-limit", "record-link"]
            .map(|action| {
                let call = vec!["factory", action, "WEB-12", "--session", SESSION];
                (call, content.to_owned())
            })
            .into(),
        _ => Vec::new(),
    }
}

/// Every fixture, which is also every seed of the fuzz targets, in a home of its own: the board,
/// the hooks of every event, `check`, `task sync`, and the subcommand that takes it run over
/// it. The other subcommands are not built yet.
#[test]
fn reads_every_fixture_without_an_internal_error() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/server/fixtures");
    let sorted = |folder: &Path| {
        let mut entries: Vec<PathBuf> = fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .collect();
        entries.sort();
        entries
    };
    // A panic in a hook is a `hook-error`, so those count too. The one that stays: an event
    // that is given the input of another event cannot read it. Of a fixture that is no hook input
    // itself, the input is one of `before-write`.
    let errors = |fixture: &Fixture, kind: &str| {
        let events = fixture.events();
        let errors = events
            .iter()
            .filter(|e| e["event"] == "internal-error" || e["event"] == "hook-error")
            .filter(|e| {
                e["error"] != "the hook input cannot be read"
                    || (kind != "hook-input" && e["hookEvent"] == "before-write")
            })
            // A seed names a transcript of the machine it stands for.
            .filter(|e| e["error"] != "the agent transcript cannot be read");
        errors.count()
    };
    let mut run = 0;
    for folder in sorted(&fixtures) {
        let kind = folder.file_name().unwrap().to_str().unwrap().to_owned();
        if NOT_INPUTS.contains(&kind.as_str()) {
            continue;
        }
        for file in sorted(&folder) {
            let name = file.file_name().unwrap().to_str().unwrap().to_owned();
            let content = fs::read(&file).unwrap();
            let fixture = task_fixture();
            let place = |path: PathBuf, content: &[u8]| {
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, content).unwrap();
            };
            let written = fixture.task().join("build.md").display().to_string();
            let mut input = json!({"session_id": "s1", "cwd": fixture.root.join("web"),
                "tool_name": "Write", "tool_input": {"file_path": written, "content": "x"}})
            .to_string()
            .into_bytes();
            let target = |table: &[(&str, &'static str)]| {
                let found = table.iter().find(|(folder, _)| *folder == kind);
                found.map(|(_, path)| *path)
            };
            if let Some(path) = target(&TASK_FIXTURES) {
                place(fixture.task().join(path), &content);
            } else if let Some(mut path) = target(&HOME_FIXTURES) {
                if name.contains("activity") {
                    path = "projects/web/claims/12.activity.json";
                } else if name.contains("manifest") {
                    path = "projects/web/snapshot/manifest.json";
                }
                place(fixture.home().join(path), &content);
            } else if kind == "task-folder" {
                // Each line of these is a file that the folder has.
                for line in String::from_utf8(content).unwrap().lines() {
                    place(fixture.task().join(line), b"");
                }
            } else if !COMMAND_INPUTS.contains(&kind.as_str()) {
                assert_eq!(kind, "hook-input", "a folder of fixtures without a place");
                if name.ends_with(".jsonl") {
                    let transcript = fixture.root.join("transcript.jsonl");
                    fs::write(&transcript, &content).unwrap();
                    input = json!({"session_id": "s1", "cwd": fixture.root.join("web"),
                        "agent_id": "a1", "agent_type": "argani:builder",
                        "agent_transcript_path": transcript})
                    .to_string()
                    .into_bytes();
                } else {
                    input = content;
                }
            }
            // The clock of the fixture does not move, so the count of its own lines is known.
            let before = errors(&fixture, &kind);

            let board = fixture.call(&["board", "--all"], b"");
            assert_ne!(code(&board), 4, "{kind}/{name}: {}", text(&board.stdout));
            let mut more = calls(&kind, &String::from_utf8_lossy(&fs::read(&file).unwrap()));
            if let Some(path) = target(&TASK_FIXTURES) {
                more.push((vec!["check", "WEB-12", path], String::new()));
            }
            more.push((vec!["task", "sync", "WEB-12"], String::new()));
            for (arguments, input) in more {
                let output = fixture.call(&arguments, input.as_bytes());
                assert_ne!(code(&output), 4, "{kind}/{name}: {}", text(&output.stdout));
            }
            for event in HOOK_EVENTS {
                let output = fixture.call(&["hook", event], &input);
                assert_eq!(code(&output), 0, "{kind}/{name}, {event}");
            }

            assert_eq!(errors(&fixture, &kind), before, "{kind}/{name}");
            run += 1;
        }
    }
    assert!(run > 100, "{run}");
}
