//! The sample projects and their temporary copies.

mod common;

use std::collections::BTreeSet;
use std::fs;

use common::directory;
use common::process::{TestHome, inherited_path, run};
use common::sample_project::{
    CODE_WITH_TESTS, DOCUMENTATION, PROJECT_PROTOCOL, SampleProject, TWO_DIRECTORIES,
    create_repository, git, original,
};

const ALL: [&str; 4] = [
    CODE_WITH_TESTS,
    DOCUMENTATION,
    PROJECT_PROTOCOL,
    TWO_DIRECTORIES,
];

#[test]
fn there_are_four_kinds_and_none_keeps_a_repository() {
    let folder = common::repository().join("sample-projects");
    let found: BTreeSet<_> = fs::read_dir(&folder)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(found, ALL.map(str::to_owned).into());
    let repositories: Vec<_> = directory::snapshot(&folder)
        .into_keys()
        .filter(|path| path.file_name() == Some(".git".as_ref()))
        .collect();
    assert_eq!(repositories, Vec::<std::path::PathBuf>::new());
}

#[test]
fn the_test_command_of_the_code_project_passes() {
    let project = SampleProject::copy(CODE_WITH_TESTS);
    let readme = fs::read_to_string(project.path().join("README.md")).unwrap();
    let command = readme.split('`').nth(1).unwrap();
    create_repository(&project.path());
    let home = TestHome::new();
    let mut shell = home.command("/bin/sh", &inherited_path());
    shell.current_dir(project.path()).args(["-c", command]);
    let (_, output) = run(&mut shell, b"").unwrap();
    assert!(output.status.success(), "{command}: {output:?}");
}

#[test]
fn the_project_with_two_directories_gets_repositories_and_a_worktree() {
    let project = SampleProject::copy(TWO_DIRECTORIES);
    let [api, web] = ["api", "web"].map(|name| project.path().join(name));
    create_repository(&api);
    create_repository(&web);
    let worktree = project.beside("web-change");
    git(
        &web,
        &[
            "worktree",
            "add",
            "--quiet",
            "-b",
            "change",
            worktree.to_str().unwrap(),
        ],
    );
    assert!(worktree.join("index.html").is_file());
}

#[test]
fn work_on_the_copies_leaves_the_originals_identical() {
    let folder = common::repository().join("sample-projects");
    let before = directory::snapshot(&folder);
    for name in ALL {
        let project = SampleProject::copy(name);
        let copied = directory::snapshot(&project.path());
        assert_eq!(
            directory::changes(&directory::snapshot(&original(name)), &copied),
            []
        );
        if name != DOCUMENTATION {
            create_repository(&project.path());
        }
        for (path, entry) in &copied {
            if matches!(entry.content, directory::Content::File(_)) {
                fs::write(project.path().join(path), "changed").unwrap();
            }
        }
        fs::write(project.path().join("added"), "new").unwrap();
    }
    assert_eq!(
        directory::changes(&before, &directory::snapshot(&folder)),
        []
    );
}

#[test]
fn a_change_of_the_original_is_caught_when_the_copy_is_dropped() {
    let original = tempfile::tempdir().unwrap();
    fs::write(original.path().join("file"), "old").unwrap();
    let project = SampleProject::of(original.path().to_owned());
    fs::write(original.path().join("file"), "new").unwrap();
    let dropped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(project)));
    assert!(dropped.is_err());
}

#[test]
fn git_runs_without_the_configuration_of_the_developer() {
    let folder = tempfile::tempdir().unwrap();
    let environment = git(
        folder.path(),
        &["-c", "alias.environment=!env", "environment"],
    );
    let has = |line: &str| environment.lines().any(|found| found == line);
    assert!(has("GIT_CONFIG_NOSYSTEM=1"), "{environment}");
    assert!(!environment.contains("CARGO_"), "{environment}");
}
