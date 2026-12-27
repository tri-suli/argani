//! What has to hold over many hook calls, not for one (PRD-06 section 9).

use std::os::unix::fs::symlink;

use super::*;

const BUILDER: &str = "argani:builder";
const SESSIONS: [&str; 4] = ["s1", "s2", "s3", "s4"];
const ACTORS: [Option<&str>; 8] = [
    None,
    Some("argani:intake"),
    Some("argani:spec-writer"),
    Some(BUILDER),
    Some("argani:reviewer"),
    Some("argani:verifier"),
    Some("argani:approver"),
    Some("Explore"),
];

/// The same sequence in every run.
struct Random(u64);

impl Random {
    fn pick<'a, T>(&mut self, list: &'a [T]) -> &'a T {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        &list[usize::try_from(self.0 >> 33).unwrap() % list.len()]
    }
}

// Neither the refusal of a shell command that names the home nor that of a skill call is in this
// corpus; both are exceptions with tests of their own.
// req: NFR-HOK-003
#[test]
fn decides_nothing_and_changes_no_project_file_over_a_corpus_outside_the_home() {
    let fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &["build.md"])]);
    let web = fixture.root.join("web");
    fs::create_dir_all(web.join(".github/workflows")).unwrap();
    fs::create_dir_all(web.join("migrations")).unwrap();
    fs::create_dir_all(fixture.root.join("other")).unwrap();
    fs::write(web.join(".github/workflows/ci.yml"), "on: push").unwrap();
    fs::write(web.join("src/app.rs"), "fn main() {}").unwrap();
    symlink(web.join("src"), web.join("link")).unwrap();
    symlink(fixture.root.join("other"), web.join("away")).unwrap();
    let folders = [
        "src",
        ".github/workflows",
        "migrations",
        "link",
        "away",
        ".",
    ];
    let names = ["app.rs", "ci.yml", "001.sql", "new.md", ".env", "build.md"];
    let verbs = [
        "rm -rf",
        "cat",
        "npm test --",
        "git commit -m",
        "sed -i s/a/b/",
        "echo x >",
        "sh",
    ];
    let inside_home = [
        "home.json",
        "projects/web/project.json",
        "projects/web/claims/12.json",
    ];
    let mut random = Random(7);
    let before = |fixture: &Fixture| {
        let mut files = fixture.files();
        files.retain(|(path, _)| !path.starts_with(fixture.home()));
        files
    };
    let project = before(&fixture);

    for call in 0..500 {
        if call == 250 {
            fixture.project("{");
        }
        let session = *random.pick(&["s1", "s9"]);
        let agent = *random.pick(&ACTORS);
        let path = web.join(random.pick(&folders)).join(random.pick(&names));
        let path = path.display().to_string();
        let tool = json!({"tool_name": "Write",
            "tool_input": {"file_path": path, "content": "x"}});
        let write = fixture.input(session, agent, tool);
        let command = format!(
            "{} {}/{}",
            random.pick(&verbs),
            random.pick(&folders),
            random.pick(&names)
        );
        let tool = json!({"tool_name": "Bash", "tool_input": {"command": command}});
        let shell = fixture.input(session, agent, tool);
        let target = if call % 5 == 0 {
            fixture.home().join(random.pick(&inside_home))
        } else {
            PathBuf::from(&path)
        };
        let tool = json!({"tool_name": "Read", "tool_input": {"file_path": target}});
        let read = fixture.input(session, agent, tool);

        for (event, input) in [
            ("before-write", write),
            ("before-shell", shell),
            ("before-read", read),
        ] {
            assert_eq!(fixture.hook(event, &input).0, "", "{event} {input}");
        }
    }

    assert_eq!(before(&fixture), project);
}

// req: NFR-HOK-005
#[test]
fn keeps_its_files_whole_under_parallel_agents_and_killed_calls() {
    let mut fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[]), (BUILDER, None, &[])]);
    let projects = fixture.home().join("projects/web");
    let claim = fs::read_to_string(fixture.claim_file()).unwrap();
    let mut records = vec![
        fixture.home().join("ledger.jsonl"),
        fixture.home().join("index.db"),
    ];
    for (number, session) in (12..).zip(SESSIONS) {
        let claim_file = projects.join(format!("claims/{number}.json"));
        fs::write(
            &claim_file,
            claim.replace("\"s1\"", &format!("\"{session}\"")),
        )
        .unwrap();
        let task = projects.join(format!("tasks/{number}-contact"));
        fs::create_dir_all(&task).unwrap();
        records.extend([claim_file, task.join("history.jsonl")]);
    }
    for record in records.iter().filter(|record| !record.exists()) {
        fs::write(record, "kept").unwrap();
    }
    let contents = || -> Vec<Vec<u8>> { records.iter().map(|r| fs::read(r).unwrap()).collect() };
    let kept = contents();
    let activity = |number: u64| -> Value {
        let file = projects.join(format!("claims/{number}.activity.json"));
        serde_json::from_slice(&fs::read(file).unwrap()).unwrap()
    };
    let input = |fixture: &Fixture, session: &str| {
        fixture.input(session, Some(BUILDER), json!({"tool_name": "Bash"}))
    };
    // A minute apart, so that every round writes the activity of every claim again.
    let time = |minute: u32| {
        format!(
            "2026-03-01T{:02}:{:02}:00.000Z",
            10 + minute / 60,
            minute % 60
        )
    };

    for round in 1..=200 {
        fixture.set_time(&time(round));
        std::thread::scope(|scope| {
            for session in SESSIONS.iter().chain(&SESSIONS) {
                let fixture = &fixture;
                scope.spawn(move || {
                    fixture.hook("after-tool", &input(fixture, session));
                    // The only one of the two that adds a line to the event log.
                    if round % 20 == 0 {
                        fixture.hook("agent-start", &input(fixture, session));
                    }
                });
            }
        });
        for (number, session) in (12..).zip(SESSIONS) {
            let found = activity(number);
            assert_eq!(found["agentSession"], session, "round {round}");
            assert_eq!(found["at"], time(round), "round {round}");
        }
    }

    // A call that is killed while it writes its coverage profile would leave one that is damaged.
    let no_profile = ("LLVM_PROFILE_FILE", "/dev/null".to_owned());
    fixture.environment.push(no_profile);
    for call in 0..100_u32 {
        fixture.set_time(&time(201 + call));
        let session = SESSIONS[call as usize % SESSIONS.len()];
        let event = ["agent-start", "agent-stop", "after-tool"][call as usize % 3];
        let input = input(&fixture, session).to_string();
        let mut child = fixture.spawn(&["hook", event], &input);
        // Later in each call than in the one before, without waiting on the clock.
        for _ in 0..call * 40 {
            std::thread::yield_now();
        }
        child.kill().unwrap();
        child.wait().unwrap();
    }

    let folder = fixture.home().join("events");
    let mut lines = 0;
    for entry in fs::read_dir(folder).unwrap() {
        for line in fs::read_to_string(entry.unwrap().path())
            .unwrap()
            .split_inclusive('\n')
        {
            assert!(line.ends_with('\n'), "{line:?}");
            // A writer that was paused for long is taken for one that was cut off.
            if line == "\n" {
                continue;
            }
            serde_json::from_str::<Value>(line).unwrap();
            lines += 1;
        }
    }
    assert!(lines >= 80, "{lines}");
    for (number, session) in (12..).zip(SESSIONS) {
        assert_eq!(activity(number)["agentSession"], session);
    }
    assert_eq!(contents(), kept);
}

/// The calls that are killed above almost never stop inside a write. Here a call stops right
/// after its first file operation, then after its second, until it ends by itself.
#[test]
fn leaves_each_file_whole_wherever_a_call_stops() {
    let mut fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    let claims = fixture.home().join("projects/web/claims");
    let (activity, old) = (claims.join("12.activity.json"), fixture.root.join("old"));
    // Also a call that stops must not leave a damaged coverage profile.
    fixture
        .environment
        .push(("LLVM_PROFILE_FILE", "/dev/null".to_owned()));
    let input = fixture.input("s1", Some(BUILDER), json!({})).to_string();

    // So that every call below replaces an activity file.
    fixture.set_time("2026-03-01T10:00:00.000Z");
    fixture.hook(
        "agent-start",
        &fixture.input("s1", Some(BUILDER), json!({})),
    );

    let mut stops = 0;
    for operation in 1.. {
        // A minute on, so that the activity is written again.
        fixture.set_time(&format!("2026-03-01T10:{operation:02}:00.000Z"));
        let _ = fs::remove_file(&old);
        let before = fs::read(&activity).unwrap();
        // A second name of the file that is there: a write into that file would show here.
        fs::hard_link(&activity, &old).unwrap();

        fixture.environment.push((
            "ARGANI_TEST_CRASH_AFTER_FILE_OPERATION",
            operation.to_string(),
        ));
        let child = fixture.spawn(&["hook", "agent-start"], &input);
        let ended = child.wait_with_output().unwrap().status.success();
        fixture.environment.pop();

        assert_eq!(
            fs::read(&old).unwrap(),
            before,
            "rewritten in place, {operation}"
        );
        for entry in fs::read_dir(fixture.home().join("events")).unwrap() {
            let content = fs::read_to_string(entry.unwrap().path()).unwrap();
            for line in content.split_inclusive('\n') {
                assert!(line.ends_with('\n'), "{operation}: {line:?}");
                serde_json::from_str::<Value>(line).unwrap();
            }
        }
        serde_json::from_slice::<Value>(&fs::read(&activity).unwrap()).unwrap();
        if ended {
            break;
        }
        stops += 1;
    }
    // The line of the event log, and the four operations of the atomic write.
    assert!(stops >= 5, "{stops}");
}

/// What the project, the artifacts, the input, and the environment say stays out of the event log.
#[test]
fn keeps_every_content_out_of_the_event_log() {
    const MARKER: &str = "secretmarker";
    let mut fixture = Fixture::new();
    fixture.claim("s1", &[(BUILDER, None, &[])]);
    fixture
        .environment
        .push(("SERVICE_TOKEN", MARKER.to_owned()));
    let task = fixture.home().join("projects/web/tasks/12-contact");
    fs::write(task.join("spec.md"), format!("# Spec: {MARKER}\n")).unwrap();
    let code = fixture.root.join("web/main.rs");
    fs::write(&code, format!("// {MARKER}\n")).unwrap();
    let spec = task.join("spec.md");
    let command = format!("cat {} && echo {MARKER}", spec.display());
    let calls = [
        ("agent-start", json!({"prompt": MARKER})),
        (
            "before-write",
            json!({"tool_name": "Write", "tool_input": {"file_path": spec, "content": MARKER}}),
        ),
        (
            "before-write",
            json!({"tool_name": "Edit", "tool_input": {"file_path": code,
                "old_string": MARKER, "new_string": MARKER}}),
        ),
        (
            "before-shell",
            json!({"tool_name": "Bash", "tool_input": {"command": command}}),
        ),
        (
            "after-tool",
            json!({"tool_name": "Bash", "tool_input": {"command": command},
                "tool_response": {"stdout": MARKER, "stderr": MARKER}}),
        ),
        ("agent-stop", json!({"last_assistant_message": MARKER})),
    ];
    for (event, rest) in calls {
        fixture.hook(event, &fixture.input("s1", Some(BUILDER), rest));
    }

    let mut lines = 0;
    for entry in fs::read_dir(fixture.home().join("events")).unwrap() {
        let content = fs::read_to_string(entry.unwrap().path()).unwrap();
        assert!(!content.contains(MARKER), "{content}");
        lines += content.lines().count();
    }
    assert!(lines >= 3, "{lines}");
}
