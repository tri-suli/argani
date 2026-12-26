//! What a hook call records, and what it must leave out of the record.

use std::time::{Duration, Instant};

use argani_platform::lock::{ActionLocks, Holder, Lock};

use super::*;

const BUILDER: &str = "argani:builder";

fn stop_with(fixture: &Fixture, name: &str, rest: &str) -> (String, String) {
    let task = format!("Task folder: {}\n{rest}", fixture.task().display());
    let path = transcript(fixture, name, &task);
    fixture.hook("agent-stop", &agent_input(fixture, BUILDER, Some(&path)))
}

// req: FR-HOK-010 AC 3
#[test]
fn takes_only_known_values_from_the_input_of_an_agent() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, Some("code"), &[])]);

    stop_with(
        &fixture,
        "a",
        "Checklist: hunter3 x\nAcceptance criteria: my password is hunter2, AC-1\nRound: hunter4",
    );
    let elsewhere = fixture.home().join("projects/hunter5/tasks/1-hunter6");
    let task = format!("Task folder: {}", elsewhere.display());
    let path = transcript(&fixture, "b", &task);
    fixture.hook("agent-stop", &agent_input(&fixture, BUILDER, Some(&path)));

    let log = serde_json::to_string(&fixture.events()).unwrap();
    assert!(
        !log.contains("hunter") && !log.contains("password"),
        "{log}"
    );
}

// PRD-06 section 10.8 steps 2 and 3: the only running agent is no answer for an input that names
// a task folder.
#[test]
fn binds_no_other_task_to_a_task_folder_it_cannot_use() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);

    for (name, folder) in [("a", "projects/web/tasks/99-gone"), ("b", "elsewhere")] {
        let task = format!("Task folder: {}", fixture.home().join(folder).display());
        let path = transcript(&fixture, name, &task);
        fixture.hook("agent-stop", &agent_input(&fixture, BUILDER, Some(&path)));
    }

    for event in fixture.named("agent-stop") {
        assert_eq!(
            (&event["task"], &event["run"]),
            (&Value::Null, &Value::Null)
        );
    }
}

#[test]
fn keeps_the_known_scopes_and_criteria_of_the_input() {
    let fixture = Fixture::new();
    fixture.project(
        "{\"language\":\"indonesian\",\"prefix\":\"WEB\",\"scopes\":[{\"name\":\"api\"}]}",
    );

    stop_with(
        &fixture,
        "a",
        "Checklist: api x\nAcceptance criteria: AC-1, AC-+0012",
    );
    stop_with(&fixture, "b", "Checklist: ux x");

    let stops = fixture.named("agent-stop");
    assert_eq!(stops[0]["scope"], "api");
    assert_eq!(stops[0]["criteria"], json!(["AC-1", "AC-12"]));
    assert_eq!(stops[1]["scope"], "ux");
}

// PRD-06 section 10.8 step 2 (a): a key that is there is used, whatever its value.
#[test]
fn binds_no_run_to_a_key_it_cannot_read() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    let unreadable = [
        "Round: abc",
        "Round: 99999999999",
        "Checklist:",
        "Acceptance criteria: zz",
    ];

    for line in ["Round: 1"].iter().chain(&unreadable) {
        stop_with(&fixture, "a", line);
    }

    let stops = fixture.named("agent-stop");
    let bound: Vec<bool> = stops.iter().map(|event| !event["run"].is_null()).collect();
    assert_eq!(bound, [true, false, false, false, false]);
}

#[test]
fn keeps_the_session_of_an_input_that_is_not_utf8() {
    let fixture = Fixture::new();
    let mut child = Command::new(&fixture.binary)
        .args(["hook", "before-write"])
        .env_clear()
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|path| ("LLVM_PROFILE_FILE", path)))
        .env("HOME", &fixture.root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let input = b"{\"session_id\":\"s9\",\"cwd\":\"\xff\"}";
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();

    assert_eq!((output.status.code(), output.stdout.len()), (Some(0), 0));
    assert_eq!(fixture.named("hook-error")[0]["session"], "s9");
}

#[test]
fn answers_a_version_question_of_the_hook_command() {
    let fixture = Fixture::new();

    assert_eq!(
        fixture.call(&["hook", "--version"], "").status.code(),
        Some(0)
    );
}

#[test]
fn reports_one_failure_of_a_call_once() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    set_mode(&fixture.claim_file(), 0o000);

    let start = fixture.input("s1", Some(BUILDER), json!({}));
    let (_, stderr) = fixture.hook("agent-start", &start);

    set_mode(&fixture.claim_file(), 0o600);
    assert_eq!(stderr.lines().count(), 1, "{stderr}");
    assert_eq!(fixture.named("hook-error").len(), 1);
}

#[test]
fn names_the_task_of_the_input_in_a_hook_error() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    set_mode(&fixture.claim_file(), 0o000);

    stop_with(&fixture, "a", "Round: 1");

    set_mode(&fixture.claim_file(), 0o600);
    let errors = fixture.named("hook-error");
    assert_eq!(errors.len(), 1);
    assert_eq!(
        (&errors[0]["project"], &errors[0]["task"]),
        (&json!("web"), &json!("WEB-12"))
    );
}

#[test]
fn has_no_input_when_the_first_user_message_has_no_text() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    let later = json!({"type": "user",
        "message": {"content": format!("Task folder: {}\nRound: 7", fixture.task().display())}});
    for (name, first) in [
        (
            "a",
            "{\"type\":\"user\",\"message\":{\"content\":[{\"type\":\"image\"}]}}",
        ),
        (
            "b",
            "{\"type\":\"user\",\"message\":{\"content\":\"\\ud83d\"}}",
        ),
    ] {
        let path = fixture.root.join(name);
        fs::write(&path, format!("{first}\n{later}\n")).unwrap();
        let input = agent_input(&fixture, BUILDER, Some(&path.display().to_string()));
        fixture.hook("agent-stop", &input);
    }

    for stop in fixture.named("agent-stop") {
        // Not the round of the later message, but that of the only running run.
        assert_eq!(stop["round"], 1, "{stop}");
    }
}

#[test]
fn counts_the_last_report_of_a_message() {
    let fixture = Fixture::new();
    let report = |id: &str, input: u64| {
        json!({"message": {"id": id, "usage": {"input_tokens": input}}}).to_string()
    };
    let path = fixture.root.join("usage.jsonl");
    let lines = [
        report("m1", 1),
        report("m2", 10),
        report("m3", 100),
        report("m2", 20),
    ];
    fs::write(&path, lines.join("\n")).unwrap();

    let input = agent_input(&fixture, BUILDER, Some(&path.display().to_string()));
    fixture.hook("agent-stop", &input);

    let tokens = &fixture.named("agent-stop")[0]["tokens"];
    assert_eq!(
        (&tokens["input"], &tokens["total"]),
        (&json!(121), &json!(121))
    );
}

#[test]
fn counts_a_message_that_is_not_utf8() {
    let fixture = Fixture::new();
    let path = fixture.root.join("a");
    let mut line = b"{\"message\":{\"id\":\"m1\",\"content\":\"\xff\",".to_vec();
    line.extend(b"\"usage\":{\"input_tokens\":5,\"output_tokens\":2}}}\n");
    fs::write(&path, line).unwrap();

    let input = agent_input(&fixture, BUILDER, Some(&path.display().to_string()));
    fixture.hook("agent-stop", &input);

    assert_eq!(fixture.named("agent-stop")[0]["tokens"]["total"], 7);
}

#[test]
fn takes_the_caller_from_the_instance_and_not_from_the_agent_type() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &["build.md"])]);
    let mut write = fixture.write(None, &fixture.file("build.md"), "x");
    // A main session that was started as an agent has a type and no instance.
    write["agent_type"] = json!(BUILDER);

    denial(fixture.decision("before-write", &write));
    assert_eq!(fixture.named("write-denied")[0]["rule"], "no-agent-run");
}

#[test]
fn judges_the_target_of_a_notebook_edit() {
    let fixture = Fixture::new();
    let tool = json!({"tool_name": "NotebookEdit",
        "tool_input": {"notebook_path": fixture.file("a.ipynb")}});

    denial(fixture.decision("before-write", &fixture.input("s1", None, tool)));
}

#[test]
fn judges_an_edit_of_every_occurrence_as_one() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &["spec.md"])]);
    fs::write(fixture.file("spec.md"), "# A draft\n\nStatus: draft\n").unwrap();

    for (every, decision) in [(false, "allow"), (true, "deny")] {
        let tool = json!({"tool_name": "Edit", "tool_input": {"file_path": fixture.file("spec.md"),
            "old_string": "draft", "new_string": "approved", "replace_all": every}});
        let input = fixture.input("s1", Some(BUILDER), tool);

        let found = fixture.decision("before-write", &input).unwrap().0;

        assert_eq!(found, decision, "replace_all {every}");
    }
}

#[test]
fn names_the_task_of_a_command_that_writes_the_home_variable() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[]);
    for home in ["${ARGANI_HOME}", "\"$HOME\"/.argani", "\"${HOME}\"/.argani"] {
        let command = format!("cat {home}/projects/web/tasks/12-contact/spec.md");

        denial(fixture.decision("before-shell", &fixture.shell(None, &command)));

        let events = fixture.named("write-denied");
        assert_eq!(events.last().unwrap()["task"], "WEB-12", "{home}");
    }
}

/// Writes a claim whose running runs take `(agent, round, criteria)`, numbered from 1.
fn claim_runs(fixture: &Fixture, runs: &[(&str, u32, &str)]) {
    fixture.claim("s1", &[]);
    let mut claim: Value =
        serde_json::from_slice(&fs::read(fixture.claim_file()).unwrap()).unwrap();
    claim["runningAgents"] = runs
        .iter()
        .enumerate()
        .map(|(index, (agent, round, criterion))| {
            json!({"run": index + 1, "role": "r", "agent": agent, "scope": "code",
                "criteria": [criterion], "stage": "review", "round": round, "revision": 1,
                "model": null, "startedAt": START, "returnCount": 0, "write": []})
        })
        .collect();
    fs::write(fixture.claim_file(), claim.to_string()).unwrap();
}

#[test]
fn records_what_the_only_run_of_an_agent_holds() {
    let fixture = Fixture::new();
    claim_runs(&fixture, &[(BUILDER, 3, "AC-2")]);

    fixture.hook("agent-stop", &agent_input(&fixture, BUILDER, None));

    let stop = &fixture.named("agent-stop")[0];
    assert_eq!(
        (
            &stop["scope"],
            &stop["criteria"],
            &stop["round"],
            &stop["run"]
        ),
        (&json!("code"), &json!(["AC-2"]), &json!(3), &json!(1))
    );
}

#[test]
fn binds_the_run_that_matches_everything_the_input_names() {
    let fixture = Fixture::new();
    claim_runs(
        &fixture,
        &[
            ("argani:reviewer", 2, "AC-1"),
            (BUILDER, 1, "AC-1"),
            (BUILDER, 2, "AC-2"),
            (BUILDER, 2, "AC-1"),
        ],
    );

    stop_with(&fixture, "a", "Round: 2\nAcceptance criteria: AC-1");

    assert_eq!(fixture.named("agent-stop")[0]["run"], 4);
}

#[test]
fn records_no_agent_whose_name_only_starts_like_an_argani_agent() {
    let fixture = Fixture::new();

    fixture.hook(
        "agent-stop",
        &agent_input(&fixture, "arganix:builder", None),
    );

    assert!(fixture.events().is_empty());
}

#[test]
fn writes_no_event_through_a_link() {
    for linked in ["folder", "file"] {
        let mut fixture = Fixture::new();
        fixture.set_time("2026-03-01T10:00:00.000Z");
        let stop = agent_input(&fixture, BUILDER, None);
        fixture.hook("agent-stop", &stop);
        let folder = fixture.home().join("events");
        let day = fs::read_dir(&folder)
            .unwrap()
            .next()
            .unwrap()
            .unwrap()
            .path();
        let kept = fs::read(&day).unwrap();
        let (link, elsewhere) = if linked == "folder" {
            (folder, fixture.root.join("elsewhere"))
        } else {
            (day.clone(), fixture.root.join("elsewhere.jsonl"))
        };
        fs::rename(&link, &elsewhere).unwrap();
        std::os::unix::fs::symlink(&elsewhere, &link).unwrap();

        let (stdout, stderr) = fixture.hook("agent-stop", &stop);
        let write = fixture.write(None, &fixture.file("spec.md"), "x");

        denial(fixture.decision("before-write", &write));
        assert_eq!(
            (stdout.as_str(), stderr.lines().count()),
            ("", 1),
            "{linked}: {stderr}"
        );
        assert_eq!(fs::read(&day).unwrap(), kept, "{linked}");
    }
}

#[test]
fn records_in_a_home_that_is_reached_through_a_link() {
    let fixture = Fixture::new();
    let real = fixture.root.join("real-home");
    fs::rename(fixture.home(), &real).unwrap();
    std::os::unix::fs::symlink(&real, fixture.home()).unwrap();

    fixture.hook("agent-stop", &agent_input(&fixture, BUILDER, None));

    assert_eq!(fixture.named("agent-stop").len(), 1);
}

// req: FR-HOK-011 AC 2
#[test]
fn records_no_stop_for_a_call_that_only_starts_a_background_agent() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    let tool = json!({"tool_name": "Agent",
        "tool_input": {"subagent_type": BUILDER, "prompt": "x", "run_in_background": true},
        "tool_response": {"status": "async_launched"}});

    fixture.hook("after-tool", &fixture.input("s1", None, tool));

    assert!(fixture.named("agent-stop").is_empty());
}

// req: FR-HOK-011 AC 3
#[test]
fn stops_without_waiting_for_the_lock_of_the_task() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    let history = fixture.task().join("history.jsonl");
    fs::write(&history, "{}\n").unwrap();
    let claim = fs::read(fixture.claim_file()).unwrap();
    let locks = ActionLocks::new(fixture.home());
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 12,
    };
    let holder = Holder {
        pid: std::process::id(),
        action: "test".to_owned(),
        task: None,
        session: None,
        since: START.to_owned(),
    };
    let held = locks.acquire(&lock, &holder).unwrap();

    let started = Instant::now();
    fixture.hook("agent-stop", &agent_input(&fixture, BUILDER, None));

    // Far below the wait limit of 10 s.
    assert!(started.elapsed() < Duration::from_secs(8));
    drop(held);
    assert_eq!(fixture.named("agent-stop").len(), 1);
    assert_eq!(fs::read(fixture.claim_file()).unwrap(), claim);
    assert_eq!(fs::read_to_string(history).unwrap(), "{}\n");
}

// req: FR-HOK-012 AC 3
#[test]
fn counts_the_whole_of_a_transcript_of_a_hundred_megabytes() {
    let fixture = Fixture::new();
    let report = |id: &str| {
        json!({"type": "assistant", "message": {"id": id, "usage": {"input_tokens": 1}}})
            .to_string()
    };
    let result = json!({"type": "user", "message": {"content":
        [{"type": "tool_result", "content": "a line\n".repeat(150_000)}]}})
    .to_string();
    let path = fixture.root.join("large.jsonl");
    let mut file = fs::File::create(&path).unwrap();
    writeln!(file, "{}", report("m1")).unwrap();
    while file.metadata().unwrap().len() < 100 * 1024 * 1024 {
        writeln!(file, "{result}").unwrap();
    }
    writeln!(file, "{}", report("m2")).unwrap();

    let input = agent_input(&fixture, BUILDER, Some(&path.display().to_string()));
    fixture.hook("agent-stop", &input);

    assert_eq!(fixture.named("agent-stop")[0]["tokens"]["total"], 2);
}
