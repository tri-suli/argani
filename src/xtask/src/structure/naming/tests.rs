use super::super::test_repository::TestRepository;

// req: FR-STR-011 AC 1, FR-STR-011 AC 5
#[test]
fn reports_names_in_the_wrong_case() {
    let repository = TestRepository::new();
    repository.write("docs/Getting_Started.md", "");
    repository.write("src/crates/argani-core/src/TaskCode.rs", "");
    repository.reports("naming: 'docs/Getting_Started.md' is not kebab-case");
    repository.reports("naming: 'src/crates/argani-core/src/TaskCode.rs' is not snake_case");
}

// req: FR-STR-011 AC 2
#[test]
fn reports_internal_labels_in_test_data() {
    let repository = TestRepository::new();
    repository.write("sample-projects/g7/README.md", "");
    repository.write("src/tests/server/fixtures/round2/a.json", "{}");
    repository.reports("naming: 'sample-projects/g7/README.md' uses an internal label");
    repository.reports("naming: 'src/tests/server/fixtures/round2/a.json' uses an internal label");
}

// req: FR-STR-011 AC 3, FR-STR-011 AC 4
#[test]
fn accepts_names_that_tools_and_languages_require() {
    let repository = TestRepository::new();
    for path in [
        "src/crates/argani-core/src/task_code/mod.rs",
        "src/resources/js/types/task-card.ts",
        "src/tests/web/unit/task-card.test.ts",
        "src/vite.config.ts",
        "src/resources/js/vite-env.d.ts",
        "src/tests/web/fixtures/.gitkeep",
        "plugins/argani/skills/factory/SKILL.md",
        ".github/workflows/check.yml",
        "src/crates/argani-core/src/sha256.rs",
        "docs/v1/installation.md",
    ] {
        repository.write(path, "");
    }
    repository.omits("naming:");
}

// req: FR-STR-007 AC 5
#[test]
fn allows_javascript_only_in_the_static_folder() {
    let repository = TestRepository::new();
    repository.write(
        "src/resources/static/browser-check.js",
        "localStorage.getItem('language');\n",
    );
    repository.write("src/resources/js/helper.js", "");
    repository
        .reports("naming: 'src/resources/js/helper.js' has an extension that is not allowed here");
    repository.omits("'src/resources/static/browser-check.js' has an extension");
}

// req: FR-STR-011 AC 7, NFR-STR-002
#[test]
fn reports_paths_that_are_not_portable() {
    let repository = TestRepository::new();
    let long = format!("docs/{}.md", "a".repeat(180));
    repository.write("docs/café.md", "");
    repository.write("docs/con.md", "");
    repository.write(&long, "");
    repository.write("docs/guide.md", "");
    // Both names go into the index, also where the disk takes them for one file.
    repository.write_untracked("docs/Guide.md", "");
    let empty = "100644,e69de29bb2d1d6434b8b29ae775ad8c2e48c5391,docs/Guide.md";
    repository.git(&["update-index", "--add", "--cacheinfo", empty]);
    repository.reports("naming: 'docs/con.md' is not portable");
    repository.reports("is longer than 180 characters");
    repository.reports("it contains the character 'é'");
    repository.reports("differs only in letter case");
}

// req: FR-STR-008 AC 5
#[test]
fn requires_the_verdict_in_artifact_fixture_names() {
    let repository = TestRepository::new();
    repository.write("src/tests/server/fixtures/intent/missing-status.md", "");
    repository.write("src/tests/server/fixtures/verify-command/anything.md", "");
    repository.reports("naming: fixture 'src/tests/server/fixtures/intent/missing-status.md' must start with 'valid-' or 'invalid-'");
    repository.omits("verify-command");
}

// req: FR-STR-011 AC 6
#[test]
fn accepts_every_name_of_the_repository_tree() {
    let repository = TestRepository::new();
    for path in [
        ".cargo/config.toml",
        ".claude/settings.json",
        ".claude/rules/code.md",
        ".claude-plugin/marketplace.json",
        ".github/ISSUE_TEMPLATE/release-checklist.md",
        ".github/workflows/check.yml",
        ".github/workflows/nightly.yml",
        ".github/workflows/release.yml",
        "docs/installation.md",
        "docs/diagrams/flow.mmd",
        "docs/release-notes/v1-0-0.md",
        "sample-projects/documentation-without-version-control/README.md",
        "plugins/argani/.claude-plugin/plugin.json",
        "plugins/argani/skills/init/SKILL.md",
        "plugins/argani/agents/spec-writer.md",
        "plugins/argani/checklists/ui-design.md",
        "plugins/argani/hooks/hooks.json",
        "plugins/argani/evals/refuses-claim/prompt.md",
        "src/.cargo/config.toml",
        "src/Cargo.toml",
        "src/Cargo.lock",
        "src/build.rs",
        "src/clippy.toml",
        "src/deny.toml",
        "src/package.json",
        "src/package-lock.json",
        "src/tsconfig.json",
        "src/vite.config.ts",
        "src/playwright.config.ts",
        "src/app/main.rs",
        "src/app/app.rs",
        "src/app/cli/commands/factory/report_handover_step.rs",
        "src/app/cli/loopback_client.rs",
        "src/app/hook/events/before_write.rs",
        "src/app/office/server.rs",
        "src/app/office/controllers/task_file.rs",
        "src/app/office/middleware/host_rule.rs",
        "src/crates/argani-core/resources/templates/spec.md",
        "src/crates/argani-messages/build.rs",
        "src/crates/argani-messages/resources/messages/en.json",
        "src/resources/js/main.ts",
        "src/resources/js/vite-env.d.ts",
        "src/resources/js/office-scene/scene.ts",
        "src/resources/views/partials/header.html",
        "src/resources/css/app.css",
        "src/resources/static/browser-check.js",
        "src/launcher/argani.sh",
        "src/tests/server/feature/common/mod.rs",
        "src/tests/server/feature/end_to_end/main.rs",
        "src/tests/server/fixtures/.gitkeep",
        "src/tests/server/fuzz/Cargo.toml",
        "src/tests/server/fuzz/Cargo.lock",
        "src/tests/server/fuzz/fuzz_targets/artifact_parser.rs",
        "src/tests/web/unit/a.test.ts",
        "src/tests/web/integration/.gitkeep",
        "src/tests/web/e2e/board.test.ts",
        "src/tests/web/fixtures/static-server.ts",
        "src/xtask/Cargo.toml",
        "src/xtask/data/allowed-dependencies.toml",
        "src/xtask/data/ci-allowlist.toml",
        "src/xtask/data/requirements.json",
        "src/xtask/data/tool-versions.toml",
        ".gitattributes",
        ".gitignore",
        "AGENTS.md",
        "CHANGELOG.md",
        "CLAUDE.md",
        "CONTRIBUTING.md",
        "SECURITY.md",
        "LICENSE",
        "README.md",
        "rust-toolchain.toml",
    ] {
        // Only the names matter here, so files of the skeleton keep their content.
        if !repository.path().join(path).exists() {
            repository.write(path, "");
        }
    }
    repository.omits("naming:");
}

// req: FR-STR-011 AC 3
#[test]
fn allows_dot_names_only_where_the_repository_tree_has_them() {
    let repository = TestRepository::new();
    repository.write("docs/a/.gitkeep", "");
    repository.omits("naming:");
    for path in [
        "src/app/.cargo/config.toml",
        "docs/.claude/settings.json",
        "src/tests/server/fuzz/.gitignore",
        "src/.github/x.yml",
    ] {
        repository.write(path, "");
        repository.reports(&format!("naming: '{path}'"));
    }
}
