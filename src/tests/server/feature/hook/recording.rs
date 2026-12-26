//! What a hook call records, and what it must leave out of the record.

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

#[test]
fn keeps_the_known_scopes_and_criteria_of_the_input() {
    let fixture = Fixture::new();
    fixture.project(
        "{\"language\":\"indonesian\",\"prefix\":\"WEB\",\"scopes\":[{\"name\":\"api\"}]}",
    );

    stop_with(
        &fixture,
        "a",
        "Checklist: api x\nAcceptance criteria: AC-1, AC-12",
    );
    stop_with(&fixture, "b", "Checklist: ux x");

    let stops = fixture.named("agent-stop");
    assert_eq!(stops[0]["scope"], "api");
    assert_eq!(stops[0]["criteria"], json!(["AC-1", "AC-12"]));
    assert_eq!(stops[1]["scope"], "ux");
}

// PRD-06 section 10.8 step 2 (a): a key that is there is used, whatever its value.
#[test]
fn binds_no_run_to_a_round_it_cannot_read() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);

    for (name, round) in [("a", "Round: abc"), ("b", "Round: 99999999999")] {
        stop_with(&fixture, name, round);
    }

    let stops = fixture.named("agent-stop");
    let runs: Vec<&Value> = stops.iter().map(|event| &event["run"]).collect();
    assert_eq!(runs, [&Value::Null, &Value::Null]);
}

// req: FR-HOK-016 AC 6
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

// req: FR-HOK-001 AC 9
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

// req: FR-HOK-012 AC 1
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
