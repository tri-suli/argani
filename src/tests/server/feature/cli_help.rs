//! The help of the groups.

use super::*;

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
