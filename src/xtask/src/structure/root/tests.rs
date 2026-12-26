use super::super::test_repository::TestRepository;
use super::*;

const INTERNAL: &str = "structure: internal document path is not allowed in the repository: ";

// req: FR-STR-001 AC 1, FR-STR-001 AC 6, FR-STR-011 AC 6
#[test]
fn accepts_the_skeleton_repository() {
    assert_eq!(TestRepository::new().lines(), Vec::<String>::new());
}

// req: FR-STR-001 AC 2, FR-STR-001 AC 3
#[test]
fn reports_an_unknown_root_entry_only_when_tracked() {
    let repository = TestRepository::new();
    repository.write_untracked("notes.md", "");
    repository.omits("notes.md");
    repository.write("notes.md", "");
    repository.reports("structure: unexpected top-level entry 'notes.md'");
}

// req: FR-STR-001 AC 4, FR-STR-001 AC 7, FR-STR-003 AC 6
#[test]
fn reports_folders_that_belong_under_the_source_folder() {
    let repository = TestRepository::new();
    repository.write("sample-projects/web-app/README.md", "");
    repository.write("Cargo.toml", "");
    repository.write("tests/flow.rs", "");
    repository.reports("structure: unexpected top-level entry 'Cargo.toml'");
    repository.reports("structure: unexpected top-level entry 'tests'");
    repository.omits("unexpected top-level entry 'sample-projects'");
}

// req: FR-STR-001 AC 5
#[test]
fn limits_the_content_of_the_claude_folder() {
    let repository = TestRepository::new();
    repository.write(".claude/settings.json", "{}");
    repository.write(".claude/rules/code.md", "");
    repository.omits(".claude");
    repository.write(".claude/commands/review.md", "");
    repository.write(".claude/CLAUDE.md", "");
    repository.reports("structure: '.claude/commands/review.md' is not allowed in .claude/");
    repository.reports("structure: '.claude/CLAUDE.md' is not allowed in .claude/");
}

// req: FR-STR-002 AC 1, FR-STR-002 AC 2, FR-STR-002 AC 3, FR-STR-002 AC 7, FR-STR-015 AC 2
#[test]
fn reports_internal_documents() {
    let repository = TestRepository::new();
    let paths = [
        "plans/office-redesign.md",
        "docs/research/notes.md",
        "docs/roadmap/board.md",
        "docs/roadmap.md",
        "docs/phase-status.md",
        "docs/notes/x.md",
        "notes/x.md",
    ];
    for path in paths {
        repository.write(path, "");
    }
    for path in paths {
        repository.reports(&format!("{INTERNAL}'{path}'"));
    }
}

// req: FR-STR-002 AC 6
#[test]
fn allows_notes_inside_task_data_and_code() {
    let repository = TestRepository::new();
    repository.write(
        "src/tests/server/fixtures/two-projects-one-waiting/notes/summary.md",
        "",
    );
    repository.write("src/app/hook/notes.rs", "");
    repository.omits("internal document");
}

// req: FR-STR-002 AC 4
#[test]
fn reports_missing_gitignore_patterns() {
    let repository = TestRepository::new();
    repository.write(".gitignore", "");
    repository.reports(
        "structure: .gitignore is missing the required pattern '.claude/settings.local.json'",
    );
    repository.reports("structure: .gitignore is missing the required pattern 'CLAUDE.local.md'");
}

// req: FR-STR-002 AC 5
#[test]
fn reports_tracked_local_files() {
    let repository = TestRepository::new();
    for path in ["CLAUDE.local.md", ".claude/settings.local.json", ".env"] {
        repository.write(path, "");
        repository.reports(&format!(
            "structure: '{path}' is a local file and must not be tracked"
        ));
    }
}

// req: FR-STR-004 AC 4, FR-TEC-013 AC 3, FR-STR-005 AC 8
#[test]
fn reports_tracked_build_output() {
    let repository = TestRepository::new();
    repository.write("src/public/build/index.html", "");
    repository.write("plugins/argani/native/argani", "");
    repository.reports("structure: 'src/public/build/index.html' is build output");
    repository.reports("structure: 'plugins/argani/native/argani' is build output");
}

// req: FR-STR-005 AC 4
#[test]
fn reports_scripts_and_skills_without_instructions_in_the_plugin() {
    let repository = TestRepository::new();
    repository.write("plugins/argani/skills/factory/helper.py", "");
    repository
        .reports("structure: 'plugins/argani/skills/factory/helper.py' is an executable script");
    repository.reports("structure: 'plugins/argani/skills/factory' has no instruction file");
}

// req: FR-STR-005 AC 5, FR-STR-005 AC 6
#[test]
fn reports_missing_and_unexpected_manifests() {
    let repository = TestRepository::new();
    repository.remove("plugins/argani/.claude-plugin/plugin.json");
    repository.write(".claude-plugin/plugin.json", "{}");
    repository
        .reports("structure: 'plugins/argani/.claude-plugin/' is missing the entry 'plugin.json'");
    repository.reports("structure: '.claude-plugin/' has an unexpected entry 'plugin.json'");
}

// req: FR-STR-005 AC 9, FR-STR-005 AC 10
#[test]
fn reports_evaluation_results_but_not_the_untracked_launcher() {
    let repository = TestRepository::new();
    repository.write_untracked("plugins/argani/native/argani", "#!/bin/sh\n");
    repository.omits("native");
    repository.write("plugins/argani/evals/refuses-claim/results/run.json", "{}");
    repository.reports(
        "structure: 'plugins/argani/evals/refuses-claim/results/run.json' is build output",
    );
}

// req: FR-STR-005 AC 1, FR-STR-005 AC 2, FR-STR-005 AC 3, FR-STR-008 AC 1
#[test]
fn rejects_unknown_entries_of_closed_folders() {
    let repository = TestRepository::new();
    for path in [
        "plugins/argani/agents/helper.md",
        "plugins/argani/checklists/speed.md",
        "plugins/argani/skills/import/SKILL.md",
        "src/tests/unit/a.rs",
    ] {
        repository.write(path, "");
    }
    for folder in [
        "plugins/argani/agents/",
        "plugins/argani/checklists/",
        "plugins/argani/skills/",
        "src/tests/",
    ] {
        repository.reports(&format!("structure: '{folder}' has an unexpected entry"));
    }
}

// req: FR-STR-005 AC 1, FR-STR-005 AC 2, FR-STR-005 AC 3
#[test]
fn defers_only_the_components_listed_as_pending() {
    let repository = TestRepository::new();
    let open = Repository::open(repository.path()).unwrap();
    let mut report = Report::default();
    required(&open, "pending = []\n", &mut report);
    let lines = report.into_lines().join("\n");
    assert!(
        lines.contains("'plugins/argani/agents/' is missing the entry 'intake.md'"),
        "{lines}"
    );
    assert!(
        lines.contains("'plugins/argani/checklists/' is missing the entry 'code.md'"),
        "{lines}"
    );
    assert!(
        lines.contains("'plugins/argani/skills/init/' is missing the entry 'SKILL.md'"),
        "{lines}"
    );

    // Every pending item names a required entry, so the data file cannot hide anything else.
    for entry in pending_entries(PENDING).unwrap() {
        assert!(
            REQUIRED.contains(&entry.as_str()),
            "{entry} is not a required entry"
        );
    }
}

// req: FR-STR-009
#[test]
fn reports_violations_ordered_by_path() {
    let repository = TestRepository::new();
    repository.write("zeta.txt", "");
    repository.write("alpha.txt", "");
    let lines = repository.lines();
    let position = |name: &str| lines.iter().position(|line| line.contains(name)).unwrap();
    assert!(position("alpha.txt") < position("zeta.txt"), "{lines:#?}");
}

// req: FR-STR-005 AC 1, FR-STR-007 AC 1
#[test]
fn reports_pending_items_that_are_no_longer_pending() {
    let repository = TestRepository::new();
    repository.git(&["rm", "--quiet", "-f", "src/app/hook/events/before_write.rs"]);
    let open = Repository::open(repository.path()).unwrap();
    let mut report = Report::default();
    required(
        &open,
        "[[pending]]\nentry = \"src/package.json\"\nphase = 2\n",
        &mut report,
    );
    let lines = report.into_lines().join("\n");
    assert!(
        lines.contains("still lists 'src/package.json', which exists"),
        "{lines}"
    );
    assert!(
        lines.contains(
            "layout: hook event 'before_write' has no file; add src/app/hook/events/before_write.rs"
        ),
        "{lines}"
    );
}

// req: FR-STR-005 AC 1
#[test]
fn requires_an_empty_pending_list_for_a_release_version() {
    let repository = TestRepository::new();
    repository.omits("must be empty");
    repository.write(
        "src/Cargo.toml",
        &super::super::test_repository::MANIFEST.replace("1.0.0-dev", "1.0.0"),
    );
    repository
        .reports("'src/xtask/data/pending-components.toml' must be empty for version '1.0.0'");
}

// req: FR-STR-009 AC 5
#[test]
fn reports_tracked_files_that_cannot_be_read() {
    use std::os::unix::fs::PermissionsExt;
    let repository = TestRepository::new();
    repository.write("docs/a.md", "");
    repository.write("docs/b.md", "");
    std::fs::set_permissions(
        repository.path().join("docs/a.md"),
        std::fs::Permissions::from_mode(0o0),
    )
    .unwrap();
    std::fs::remove_file(repository.path().join("docs/b.md")).unwrap();
    repository.reports("structure: 'docs/a.md' cannot be read");
    repository.reports("structure: 'docs/b.md' is tracked but missing from the working tree");
}
