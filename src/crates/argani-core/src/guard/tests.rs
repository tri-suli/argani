use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use super::testing::Fixture;
use super::*;
use crate::home::ArganiHome;
use crate::home::testing::{home, tree};

const BUILDER: &str = "argani:builder";

// req: FR-HOK-002 AC 3
#[test]
fn has_no_opinion_outside_the_home() {
    let fixture = Fixture::new();
    fs::write(fixture.project.join("argani.json"), "{broken").unwrap();
    fs::write(
        fixture.home.root().join("projects/web/project.json"),
        "{broken",
    )
    .unwrap();
    let before = tree(fixture.folder.path());
    let sibling = format!("{}-other/x", fixture.home.root().display());

    for path in [
        "src/app.rs",
        ".github/workflows/ci.yml",
        ".git/config",
        "CLAUDE.md",
        sibling.as_str(),
        "/etc/hosts",
    ] {
        assert_eq!(
            fixture.write(Caller::Subagent("argani:reviewer"), path),
            None,
            "{path}"
        );
        assert_eq!(fixture.main(path), None, "{path}");
    }
    assert_eq!(tree(fixture.folder.path()), before);
}

// req: FR-HOK-002 AC 2
#[test]
fn judges_a_link_into_a_task_folder_as_the_folder_itself() {
    let fixture = Fixture::new();
    fs::create_dir_all(fixture.project.join("docs")).unwrap();
    symlink(&fixture.task, fixture.project.join("docs/task")).unwrap();

    assert_eq!(fixture.main("docs/task/spec.md"), Some("no-agent-run"));
    assert_eq!(
        fixture.main(fixture.task.join("spec.md")),
        Some("no-agent-run")
    );
}

#[test]
fn resolves_links_before_parent_segments() {
    let fixture = Fixture::new();
    let notes = fixture.task.join("notes");
    symlink(&notes, fixture.project.join("jump")).unwrap();

    // Textually `jump/..` is the project folder; the kernel goes to the task folder.
    assert_eq!(fixture.main("jump/../spec.md"), Some("no-agent-run"));
    assert_eq!(fixture.main("jump/./new.md"), Some("human-notes"));
    // A link chain, relative and absolute, and a file link.
    symlink("jump", fixture.project.join("hop")).unwrap();
    symlink(fixture.task.join("spec.md"), fixture.project.join("alias")).unwrap();
    assert_eq!(fixture.main("hop/x"), Some("human-notes"));
    assert_eq!(fixture.main("alias"), Some("no-agent-run"));
    // A link to a file that does not exist yet.
    symlink(
        fixture.task.join("plan.md"),
        fixture.project.join("dangling"),
    )
    .unwrap();
    assert_eq!(fixture.main("dangling"), Some("no-agent-run"));
    // Parent segments that leave the home again.
    assert_eq!(fixture.main("jump/../../../../../../web/src/a"), None);
}

#[test]
fn compares_the_real_form_of_the_home() {
    let fixture = Fixture::new();
    let link = fixture.folder.path().join("link-home");
    symlink(fixture.home.root(), &link).unwrap();
    let linked = Fixture {
        home: ArganiHome::locate(Some(link.as_os_str()), None).unwrap(),
        ..fixture
    };

    let real = linked.task.join("spec.md");
    assert_eq!(linked.main(real), Some("no-agent-run"));
    assert_eq!(linked.main(link.join("home.json")), Some("binary-only"));
}

#[test]
fn keeps_a_path_that_cannot_be_resolved_inside_when_it_is_written_as_one() {
    let fixture = Fixture::new();
    symlink("loop", fixture.task.join("loop")).unwrap();
    symlink("loop", fixture.project.join("loop")).unwrap();

    assert_eq!(
        fixture.main(fixture.task.join("loop/x")),
        Some("guard-error")
    );
    assert_eq!(fixture.main("loop/x"), None);
}

#[test]
fn reports_a_target_that_cannot_be_looked_at_as_a_guard_error() {
    let fixture = Fixture::new();
    fs::set_permissions(&fixture.task, fs::Permissions::from_mode(0o000)).unwrap();

    let found = fixture.main(fixture.task.join("spec.md"));

    fs::set_permissions(&fixture.task, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(found, Some("guard-error"));
}

// req: FR-HOK-004 AC 4
#[test]
fn keeps_every_file_outside_a_task_folder_for_the_binary() {
    let fixture = Fixture::new();
    let root = fixture.home.root();

    for path in [
        "home.json",
        "board.json",
        "office.json",
        "bin/argani",
        "ledger.jsonl",
        "index.db",
        "knowledge/a.md",
        "events/2026-01-01.jsonl",
        "improvement/a",
        "locks/a",
        "tmp/a",
        "projects/web/project.json",
        "projects/web/snapshot.json",
        "projects/web/snapshot/a",
        "projects/web/claims/12.json",
        "projects/web/.staging/a",
        "projects/web/tasks/.12-contact/spec.md",
        "projects/web/tasks/12-contact",
        "projects/web/tasks/notes/spec.md",
        "projects/.web/tasks/12-contact/spec.md",
        "",
    ] {
        let path = root.join(path);
        assert_eq!(fixture.main(&path), Some("binary-only"), "{path:?}");
        assert_eq!(
            fixture.write(Caller::Subagent(BUILDER), &path),
            Some("binary-only"),
            "{path:?}"
        );
    }
}

// req: FR-HOK-004 AC 2, FR-BRD-022 AC 2, FR-ART-029 AC 8
#[test]
fn keeps_the_files_of_the_binary_in_a_task_folder() {
    let fixture = Fixture::new();

    for name in [
        "request.md",
        "handover.md",
        "needs-human.md",
        "cancel.md",
        "time-limit.md",
        "task.json",
        "history.jsonl",
        "ratings.jsonl",
        "review/round-1/checklists.md",
        "review/round-1/change.diff",
        "review/round-1/drift.md",
        "review/round-1/spec-before.md",
        "review/round-1/verification-before.md",
        "review/round-1/acceptance.md",
        "review/round-1/evidence/ac-1-output.log",
        "review/round-1/review-human.md",
        "revisions",
        "revisions/1/spec.md",
        ".tmp-12-ab",
        "review/round-1/.tmp-12-ab",
    ] {
        let path = fixture.task.join(name);
        assert_eq!(
            fixture.write(Caller::Subagent(BUILDER), &path),
            Some("binary-only"),
            "{name}"
        );
        assert_eq!(fixture.main(&path), Some("binary-only"), "{name}");
    }
}

// req: FR-HOK-004 AC 3
#[test]
fn keeps_the_notes_of_the_human() {
    let fixture = Fixture::new();
    fs::write(fixture.task.join("notes/idea.md"), "mine").unwrap();

    for name in ["notes/idea.md", "notes/new.md", "notes", "notes/a/b"] {
        let path = fixture.task.join(name);
        assert_eq!(fixture.main(&path), Some("human-notes"), "{name}");
        assert_eq!(
            fixture.write(Caller::Subagent(BUILDER), &path),
            Some("human-notes"),
            "{name}"
        );
    }
}

// req: FR-HOK-004 AC 1
#[test]
fn keeps_the_main_session_from_writing_task_files() {
    let fixture = Fixture::new();
    let intent = fixture.task.join("intent.md");
    fs::write(&intent, "Status: draft\n").unwrap();

    assert_eq!(fixture.main(&intent), Some("no-agent-run"));
    assert_eq!(fs::read_to_string(&intent).unwrap(), "Status: draft\n");
}

#[test]
fn refuses_every_write_to_a_cancelled_task() {
    let fixture = Fixture::new();
    fs::write(fixture.task.join("cancel.md"), "").unwrap();
    let spec = fixture.task.join("spec.md");

    assert_eq!(fixture.main(&spec), Some("task-cancelled"));
    assert_eq!(
        fixture.write(Caller::Subagent(BUILDER), &spec),
        Some("task-cancelled")
    );
}

#[test]
fn has_no_opinion_without_a_home() {
    let (_folder, home) = home();
    let actor = Actor {
        session: None,
        caller: Caller::Main,
    };
    let target = locate(
        &home,
        Path::new("/"),
        home.root().join("x").to_str().unwrap(),
    );

    let decision = judge_write(&home, &target, &actor, Change::Write(None));

    assert_eq!(decision, Decision::None);
    assert!(!home.root().exists());
}

#[test]
fn refuses_everything_in_a_home_that_must_not_be_written_without_an_event() {
    for content in [Some("{\"schemaVersion\":2}"), Some("{"), None] {
        let fixture = Fixture::new();
        let file = fixture.home.root().join("home.json");
        match content {
            Some(content) => fs::write(&file, content).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }
        let path = fixture.task.join("spec.md");

        let decision = fixture.judge(
            Caller::Subagent(BUILDER),
            path.to_str().unwrap(),
            Change::Write(None),
        );

        let expected = Denial {
            rule: Rule::BinaryOnly,
            path: path.display().to_string(),
            logged: false,
        };
        assert_eq!(decision, Decision::Deny(expected), "{content:?}");
        assert_eq!(fixture.main("src/a"), None);
    }
}

#[test]
fn names_every_rule_as_the_event_log_writes_it() {
    let rules = [
        Rule::BinaryOnly,
        Rule::HumanNotes,
        Rule::TaskCancelled,
        Rule::NoAgentRun,
        Rule::ClaimSchemaNewer,
        Rule::ClaimNotHeld,
        Rule::AgentNotRunning,
        Rule::NotYourOutput(Vec::new()),
        Rule::VerdictLine,
        Rule::StatusChanged,
        Rule::ContentUnknown,
        Rule::GuardError,
        Rule::ShellTouchesHome,
        Rule::TextMarkerLine,
        Rule::FromSkillForm,
    ];
    let names: Vec<_> = rules.iter().map(Rule::name).collect();
    assert_eq!(
        names,
        [
            "binary-only",
            "human-notes",
            "task-cancelled",
            "no-agent-run",
            "claim-schema-newer",
            "claim-not-held",
            "agent-not-running",
            "not-your-output",
            "verdict-line",
            "status-changed",
            "content-unknown",
            "guard-error",
            "shell-touches-home",
            "text-marker-line",
            "from-skill-form",
        ]
    );
}

#[test]
fn compares_with_the_home_as_written_when_it_cannot_be_resolved() {
    let (folder, home) = home();
    let root = home.root();
    symlink(root, root).unwrap();

    let target = locate(&home, folder.path(), "a");

    assert_eq!(target, Target::Outside);
    assert_eq!(failed_write(&home, &target), Decision::None);
    let inside = Target::Unresolved {
        path: root.join("a"),
    };
    assert_eq!(failed_write(&home, &inside), Decision::None);

    let installation = Installation {
        home: Some(&home),
        user_home: None,
        launcher: None,
    };
    let command = format!("cat {}/a", root.display());
    let event = ShellEvent {
        command: &command,
        cwd: folder.path(),
        actor: Actor {
            session: None,
            caller: Caller::Main,
        },
    };
    assert_eq!(refuse_shell(&installation, &event, &|| Ok(false)), None);
}

// Only Linux allows a name that is not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn finds_no_task_below_a_name_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let fixture = Fixture::new();
    let name = std::ffi::OsStr::from_bytes(b"\xff");
    let folder = fixture.task.join(name);
    fs::create_dir(&folder).unwrap();
    symlink(&folder, fixture.task.join("link")).unwrap();

    let target = locate(&fixture.home, &fixture.project, &fixture.path("link/a"));

    assert!(
        matches!(target, Target::Home { task: None, .. }),
        "{target:?}"
    );
}

#[test]
fn finds_the_home_behind_a_second_name_of_its_folder() {
    let folder = tempfile::tempdir().unwrap();
    let real = folder.path().join("real");
    fs::create_dir_all(real.join("a")).unwrap();
    let other = folder.path().join("other");
    symlink(&real, &other).unwrap();

    let found = |path: &Path| super::path::below(&other, path);

    assert_eq!(found(&real.join("a/b")), Some("a/b".into()));
    assert_eq!(found(&real), Some("".into()));
    assert_eq!(found(&other.join("a")), Some("a".into()));
    assert_eq!(found(folder.path()), None);
}

#[test]
fn tells_a_name_from_another_spelling_of_it() {
    let folder = tempfile::tempdir().unwrap();
    fs::create_dir(folder.path().join("web")).unwrap();

    assert!(super::path::is_listed(folder.path(), "web"));
    assert!(!super::path::is_listed(folder.path(), "WEB"));
}

#[test]
fn follows_a_long_chain_of_links_into_the_home() {
    let fixture = Fixture::new();
    let mut target = fixture.home.root().join("home.json");
    for name in ["a", "b", "c", "d", "e"] {
        let link = fixture.project.join(name);
        symlink(&target, &link).unwrap();
        target = link;
    }

    assert_eq!(fixture.main(&target), Some("binary-only"));
}

#[test]
fn permits_no_read_of_a_file_it_cannot_look_at() {
    let fixture = Fixture::new();
    let path = fixture.path("spec.md");
    fs::set_permissions(&fixture.task, fs::Permissions::from_mode(0o000)).unwrap();

    let found = judge_read(&fixture.home, &fixture.project, &path);

    fs::set_permissions(&fixture.task, fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(found, Decision::None);
}

#[test]
fn follows_a_link_to_a_name_with_a_leading_dot() {
    let folder = tempfile::tempdir().unwrap();
    let base = folder.path().canonicalize().unwrap();
    symlink("./there", base.join("link")).unwrap();

    let found = path::resolve(&base, Path::new("link/x")).unwrap();

    assert_eq!(found, base.join("there/x"));
}
