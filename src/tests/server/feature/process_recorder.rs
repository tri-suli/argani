//! The process recorder, tried with a script in the place of the binary.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;

use common::process::{TestHome, run, write_file};
use common::recorder::{Allowed, Call, Recorder, violations};
use common::sample_project::{CODE_WITH_TESTS, SampleProject, create_repository, git};

/// Runs `body` as the binary under test in `folder` and returns its process id.
fn run_binary(recorder: &Recorder, folder: &Path, body: &str) -> u32 {
    let home = TestHome::new();
    let script = home.home().join("argani");
    // The last line keeps the shell from replacing itself with the last program.
    let content = format!("#!/bin/sh\nset -e\n{body}\nexit 0\n");
    write_file(&script, content.as_bytes(), "755");
    let mut command = home.command(&script, &recorder.search_path());
    command.current_dir(folder);
    let (process, output) = run(&mut command, b"").unwrap();
    assert!(output.status.success(), "{output:?}");
    process
}

/// A process id that may be judged, for calls written by hand.
fn started() -> u32 {
    run(&mut Command::new("/bin/sh"), b"").unwrap().0
}

// req: FR-QAS-009 AC 2
#[test]
fn a_commit_by_the_binary_fails_and_a_push_of_the_project_passes() {
    let project = SampleProject::copy(CODE_WITH_TESTS);
    let folder = project.path().canonicalize().unwrap();
    create_repository(&folder);
    let remote = project.beside("remote.git");
    git(
        &folder,
        &["init", "--quiet", "--bare", remote.to_str().unwrap()],
    );
    git(
        &folder,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&folder, &["config", "push.default", "current"]);

    let mutant = Recorder::new();
    let process = run_binary(
        &mutant,
        &folder,
        "git -c user.name=Test -c user.email=test@example.com commit -q --allow-empty -m Mutant",
    );
    let found = violations(&mutant.calls(), process, &Allowed::default());
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].contains("commit -q --allow-empty -m Mutant"),
        "{found:?}"
    );
    assert!(
        found[0].contains(&format!("in {} ", folder.display())),
        "{found:?}"
    );
    assert!(found[0].ends_with("it changes the repository"), "{found:?}");

    let recorder = Recorder::new();
    let process = run_binary(&recorder, &folder, "/bin/sh -c 'git push -q origin'");
    let allowed = Allowed {
        project_commands: vec![("git push -q origin".to_owned(), folder.clone())],
        ..Allowed::default()
    };
    let calls = recorder.calls();
    assert_eq!(violations(&calls, process, &allowed), Vec::<String>::new());
    assert!(
        calls
            .iter()
            .any(|call| call.program == "git" && call.arguments == ["push", "-q", "origin"]),
        "{calls:?}"
    );
}

#[test]
fn wrappers_record_arguments_and_only_direct_calls_are_judged() {
    let folder = tempfile::tempdir().unwrap();
    let recorder = Recorder::new();
    recorder.stand_in("claude", "a version");
    let process = run_binary(
        &recorder,
        folder.path(),
        // No command substitution: some shells give its program another parent.
        "claude --version >version\nread -r line <version || :\n[ \"$line\" = 'a version' ]\n\
         sh -c 'xdg-open \"two words\" \"\"; :'",
    );
    let calls = recorder.calls();
    let opened = calls
        .iter()
        .find(|call| call.program == "xdg-open")
        .unwrap();
    assert_eq!(opened.arguments, ["two words", ""]);
    assert_ne!(opened.parent, process);
    let found = violations(&calls, process, &Allowed::default());
    assert_eq!(found.len(), 2, "{found:?}");
}

#[test]
fn the_table_of_programs_is_closed() {
    let binary = started();
    let call = move |line: &[&str]| Call {
        program: line[0].to_owned(),
        arguments: line[1..].iter().map(|word| (*word).to_owned()).collect(),
        directory: PathBuf::from("/work"),
        parent: binary,
    };
    let allowed = Allowed {
        project_commands: vec![("npm test".to_owned(), "/work".into())],
        factory_start: Some("/package/argani".into()),
        browser: true,
    };
    let judge =
        |line: &[&str], allowed: &Allowed| violations(&[call(line)], binary, allowed).is_empty();

    for line in [
        &["/bin/sh", "-c", "npm test"][..],
        &["claude", "--version"],
        &["sh", "/package/argani", "hook", "before-write"],
        &["xdg-open", "http://127.0.0.1:4100/questions"],
        &["open", "http://127.0.0.1:4100/"],
        &["/package/argani", "office", "serve", "--port", "4100"],
        &["/home/bin/argani", "--version"],
    ] {
        assert!(judge(line, &allowed), "{line:?}");
    }
    for line in [
        &["/bin/sh", "-c", "npm publish"][..],
        &["claude", "--print"],
        &["sh", "/other/argani", "hook", "before-write"],
        &["xdg-open", "http://example.com/"],
        &["xdg-open", "http://127.0.0.1:4100@example.com/"],
        &["/package/argani", "--version"],
        &["git", "status"],
    ] {
        assert!(!judge(line, &allowed), "{line:?}");
    }
    // The conditions of the rows.
    for line in [
        &["/bin/sh", "-c", "npm test"][..],
        &["claude", "--version"],
        &["sh", "/package/argani", "hook", "before-write"],
        &["xdg-open", "http://127.0.0.1:4100/"],
    ] {
        assert!(!judge(line, &Allowed::default()), "{line:?}");
    }
    let elsewhere = Call {
        directory: "/elsewhere".into(),
        ..call(&["/bin/sh", "-c", "npm test"])
    };
    assert_eq!(violations(&[elsewhere], binary, &allowed).len(), 1);
}

#[test]
fn every_wrapped_program_is_found_and_recorded() {
    let folder = tempfile::tempdir().unwrap();
    let recorder = Recorder::new();
    run_binary(
        &recorder,
        folder.path(),
        "git --version >version\nsh -c :\nclaude\nxdg-open a\nopen b",
    );
    let programs: Vec<String> = recorder
        .calls()
        .into_iter()
        .map(|call| call.program)
        .collect();
    assert_eq!(programs, ["git", "sh", "claude", "xdg-open", "open"]);
}

#[test]
fn an_argument_that_is_not_utf_8_keeps_the_record() {
    let folder = tempfile::tempdir().unwrap();
    let recorder = Recorder::new();
    run_binary(
        &recorder,
        folder.path(),
        "claude \"$(printf '\\377')\"\nopen after",
    );
    let calls = recorder.calls();
    assert_eq!(calls.len(), 2, "{calls:?}");
    assert_eq!(calls[0].arguments, ["\u{fffd}"]);
}

#[test]
fn every_git_subcommand_that_changes_a_repository_is_named_so() {
    // PRD-14 section 10.6.
    let subcommands = "add am apply branch checkout cherry-pick clean clone commit config fetch \
        gc init merge mv pull push rebase reset restore revert rm stash switch tag update-ref \
        worktree";
    let binary = started();
    for subcommand in subcommands.split_whitespace() {
        let call = Call {
            program: "git".to_owned(),
            arguments: vec![subcommand.to_owned()],
            directory: "/work".into(),
            parent: binary,
        };
        let found = violations(&[call], binary, &Allowed::default());
        assert!(found[0].ends_with("it changes the repository"), "{found:?}");
    }
}

#[test]
fn programs_see_only_the_environment_of_the_test() {
    let home = TestHome::new();
    let mut command = home.command("/usr/bin/env", "/nowhere".as_ref());
    let (_, output) = run(&mut command, b"").unwrap();
    let environment = String::from_utf8(output.stdout).unwrap();
    let found: BTreeSet<&str> = environment.lines().collect();
    let expected = [
        format!("ARGANI_HOME={}", home.product_home().display()),
        format!("HOME={}", home.home().display()),
        "PATH=/nowhere".to_owned(),
    ];
    assert_eq!(found, expected.iter().map(String::as_str).collect());
}

#[test]
fn a_program_that_leaves_a_child_behind_has_it_killed() {
    let folder = tempfile::tempdir().unwrap();
    let pipe = folder.path().join("pipe");
    assert!(
        Command::new("mkfifo")
            .arg(&pipe)
            .status()
            .unwrap()
            .success()
    );
    let (sender, receiver) = mpsc::channel();
    let reading = pipe.clone();
    // Ends only when no process holds the pipe for writing any more.
    std::thread::spawn(move || sender.send(fs::read(reading).map(|_| ())));
    let mut command = Command::new("/bin/sh");
    command
        .current_dir(folder.path())
        .args(["-c", "exec 3>pipe; sleep 60 >/dev/null 2>&1 &"]);

    run(&mut command, b"").unwrap();

    receiver
        .recv_timeout(Duration::from_secs(10))
        .unwrap()
        .unwrap();
}

#[test]
#[should_panic(expected = "was not started")]
fn judging_a_process_that_no_test_started_is_a_mistake() {
    violations(&[], u32::MAX, &Allowed::default());
}

#[test]
fn a_program_that_runs_nothing_breaks_no_rule() {
    let folder = tempfile::tempdir().unwrap();
    let recorder = Recorder::new();
    let process = run_binary(&recorder, folder.path(), ":");
    let found = violations(&recorder.calls(), process, &Allowed::default());
    assert_eq!(found, Vec::<String>::new());
}

#[test]
fn calls_made_at_the_same_time_are_each_recorded_whole() {
    let folder = tempfile::tempdir().unwrap();
    let recorder = Recorder::new();
    let long = "a".repeat(20_000);
    let script = format!(
        "long={long}\ni=0\nwhile [ $i -lt 30 ]; do claude $i \"$long\" & i=$((i+1)); done\nwait"
    );
    run_binary(&recorder, folder.path(), &script);
    let mut found = BTreeSet::new();
    for call in recorder.calls() {
        assert_eq!(call.program, "claude");
        assert!(call.arguments.len() == 2 && call.arguments[1] == long);
        found.insert(call.arguments[0].parse::<u32>().unwrap());
    }
    assert_eq!(found, (0..30).collect());
}

#[test]
fn what_the_runner_reports_is_judged_like_a_wrapped_call() {
    let recorder = Recorder::new();
    let binary = started();
    let line = serde_json::json!({
        "program": "/bin/sh", "arguments": ["-c", "npm publish"],
        "directory": "/work", "parent": binary,
    });
    fs::write(recorder.runner_log(), format!("{line}\n")).unwrap();

    let found = violations(&recorder.calls(), binary, &Allowed::default());

    assert_eq!(found, ["'/bin/sh -c npm publish' in /work is not allowed"]);
}
