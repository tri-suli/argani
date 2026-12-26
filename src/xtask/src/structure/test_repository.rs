//! A temporary git repository that satisfies every structure check, for tests to break.

use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

pub struct TestRepository {
    directory: TempDir,
}

const CRATES: [(&str, &str); 3] = [
    (
        "argani-core",
        "[dependencies]\nargani-messages = { path = \"../argani-messages\" }\n",
    ),
    ("argani-messages", ""),
    ("argani-platform", ""),
];

/// The registration of the event files that the skeleton already has.
pub const EVENT_CALLS: &str = "events::before_write::handle(); events::before_shell::handle(); events::agent_start::handle(); events::agent_stop::handle(); events::after_tool::handle(); events::session_start::handle(); events::before_read::handle();";

pub const MANIFEST: &str = r#"[workspace]
members = ["crates/*", "xtask"]
default-members = [".", "crates/argani-core", "crates/argani-messages", "crates/argani-platform"]

[workspace.lints.rust]
unsafe_code = "forbid"

[workspace.lints.clippy]
unwrap_used = "deny"
expect_used = "deny"
panic = "deny"

[workspace.package]
version = "1.0.0-dev"
edition = "2024"
rust-version = "1.101.0"

[profile.release]
strip = true

[package]
name = "argani"
version.workspace = true
edition.workspace = true
rust-version.workspace = true

[[bin]]
name = "argani"
path = "app/main.rs"

[lints]
workspace = true
"#;

const PLATFORM_LINTS: &str = "[lints.rust]\nunsafe_code = \"deny\"\n\n[lints.clippy]\nunwrap_used = \"deny\"\n\
    expect_used = \"deny\"\npanic = \"deny\"\nundocumented_unsafe_blocks = \"deny\"\n";

pub fn crate_manifest(name: &str, rest: &str) -> String {
    let lints = if name == "argani-platform" {
        PLATFORM_LINTS
    } else {
        "[lints]\nworkspace = true\n"
    };
    format!(
        "[package]\nname = \"{name}\"\nversion.workspace = true\nedition.workspace = true\nrust-version.workspace = true\n{rest}\n{lints}"
    )
}

impl TestRepository {
    pub fn new() -> Self {
        let repository = Self {
            directory: TempDir::new().unwrap(),
        };
        repository.git(&["init", "--quiet", "--initial-branch=develop"]);
        let gitignore = "/src/target/\n/src/public/build/\n/src/node_modules/\n/src/test-results/\n\
            /src/tests/server/fuzz/target/\n/src/tests/server/fuzz/corpus/\n\
            /src/tests/server/fuzz/artifacts/\n/src/tests/server/fuzz/coverage/\n\
            /plugins/argani/evals/**/results/\n/plugins/argani/native/\n.env\n\
            .claude/settings.local.json\nCLAUDE.local.md\n.claude-memory\n.superpowers/\n\
            .playwright-mcp/\nplans/\n.idea/\n.vscode/\n.zed/\n";
        for (path, content) in [
            (".gitignore", gitignore),
            (".gitattributes", "* text=auto eol=lf\n"),
            ("README.md", "# Argani\n"),
            ("LICENSE", "MIT\n"),
            ("SECURITY.md", "# Security policy\n"),
            ("AGENTS.md", "[Contributing](CONTRIBUTING.md)\n"),
            (
                "CLAUDE.md",
                "@AGENTS.md\n\n[Contributing](CONTRIBUTING.md)\n",
            ),
            (
                "CONTRIBUTING.md",
                "`cargo xtask build`, `cargo xtask check`\n",
            ),
            ("CHANGELOG.md", "# Changelog\n\n## [Unreleased]\n"),
            (
                "rust-toolchain.toml",
                "[toolchain]\nchannel = \"1.101.0\"\n",
            ),
            (
                ".cargo/config.toml",
                "[alias]\nxtask = \"run --manifest-path src/Cargo.toml --package xtask --\"\n",
            ),
            (
                "src/.cargo/config.toml",
                "[alias]\nxtask = \"run --package xtask --\"\n",
            ),
            (
                ".claude-plugin/marketplace.json",
                "{\"owner\": {\"name\": \"tri-suli\"}, \"plugins\": []}\n",
            ),
            (
                ".github/ISSUE_TEMPLATE/release-checklist.md",
                "# Release checklist\n",
            ),
            (
                ".github/workflows/check.yml",
                "jobs:\n  check:\n    steps:\n      - run: npm ci\n        working-directory: src\n      \
                - run: npx playwright install --with-deps --only-shell chromium\n        working-directory: src\n      \
                - run: cargo xtask check\n",
            ),
            (
                ".github/workflows/nightly.yml",
                "jobs:\n  nightly:\n    steps:\n      - run: cargo xtask nightly\n",
            ),
            (
                "plugins/argani/.claude-plugin/plugin.json",
                "{\"name\": \"argani\"}\n",
            ),
            (
                "src/crates/argani-messages/resources/messages/en.json",
                "{}\n",
            ),
            (
                "src/crates/argani-messages/resources/messages/id.json",
                "{}\n",
            ),
            ("src/tests/server/fixtures/.gitkeep", ""),
            ("src/tests/server/feature/common/.gitkeep", ""),
            ("src/tests/web/unit/.gitkeep", ""),
            ("src/tests/web/integration/.gitkeep", ""),
            ("src/tests/web/e2e/.gitkeep", ""),
            ("src/tests/web/fixtures/.gitkeep", ""),
            (
                "src/package.json",
                "{\"engines\": {\"node\": \"^24.14.0\"}}\n",
            ),
            ("src/package-lock.json", "{}\n"),
            (
                "src/tsconfig.json",
                "{\"compilerOptions\": {\"strict\": true}}\n",
            ),
            (
                "src/playwright.config.ts",
                "export default { retries: 0 };\n",
            ),
            (
                "src/vite.config.ts",
                "export default { build: { emptyOutDir: true, target: ['chrome111', 'edge111', 'firefox128', 'safari16.4'] } };\n",
            ),
            ("src/resources/css/app.css", ""),
            (
                "src/resources/js/constants/language.ts",
                "const KEY = 'argani-language';\nexport { KEY };\n",
            ),
            (
                "src/resources/static/browser-check.js",
                "window.localStorage.getItem('argani-language');\n",
            ),
            (
                "src/resources/views/index.html",
                "<p>Your browser is too old. Chrome 111, Edge 111, Firefox 128, Safari 16.4</p>\n<p>Browser Anda terlalu lama. Chrome 111, Edge 111, Firefox 128, Safari 16.4</p>\n",
            ),
            ("src/Cargo.toml", MANIFEST),
            ("src/app/main.rs", "mod app;\nmod hook;\n\nfn main() {}\n"),
            ("src/app/hook/mod.rs", "mod events;\n"),
            (
                "src/app/hook/events/mod.rs",
                "mod after_tool;\nmod agent_start;\nmod agent_stop;\nmod before_read;\nmod before_shell;\nmod before_write;\nmod session_start;\n",
            ),
            (
                "src/app/app.rs",
                &format!("pub fn run() {{ {EVENT_CALLS} }}\n"),
            ),
            ("src/app/hook/events/before_write.rs", ""),
            ("src/app/hook/events/before_shell.rs", ""),
            ("src/app/hook/events/agent_start.rs", ""),
            ("src/app/hook/events/agent_stop.rs", ""),
            ("src/app/hook/events/after_tool.rs", ""),
            ("src/app/hook/events/session_start.rs", ""),
            ("src/app/hook/events/before_read.rs", ""),
            ("src/xtask/src/main.rs", "fn main() {}\n"),
        ] {
            repository.write(path, content);
        }
        repository.write("src/xtask/Cargo.toml", &crate_manifest("xtask", ""));
        for (name, rest) in CRATES {
            repository.write(
                &format!("src/crates/{name}/Cargo.toml"),
                &crate_manifest(name, rest),
            );
            repository.write(&format!("src/crates/{name}/src/lib.rs"), "");
        }
        repository
    }

    pub fn path(&self) -> &Path {
        self.directory.path()
    }

    pub fn git(&self, arguments: &[&str]) {
        let status = Command::new("git")
            .args(["-c", "user.name=test", "-c", "user.email=test@example.com"])
            .args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"])
            .args(arguments)
            .current_dir(self.path())
            .status()
            .unwrap();
        assert!(status.success(), "git {arguments:?}");
    }

    pub fn write_untracked(&self, path: &str, content: &str) {
        let file = self.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }

    pub fn write(&self, path: &str, content: &str) {
        self.write_untracked(path, content);
        self.git(&["add", "--force", "--", path]);
    }

    pub fn remove(&self, path: &str) {
        self.git(&["rm", "--quiet", "--force", "--", path]);
    }

    pub fn lines(&self) -> Vec<String> {
        super::check(self.path())
    }

    /// Fails unless a reported line contains `expected`.
    #[track_caller]
    pub fn reports(&self, expected: &str) {
        let lines = self.lines();
        assert!(
            lines.iter().any(|line| line.contains(expected)),
            "missing {expected:?} in {lines:#?}"
        );
    }

    /// Fails when a reported line contains `unwanted`.
    #[track_caller]
    pub fn omits(&self, unwanted: &str) {
        let lines = self.lines();
        assert!(
            !lines.iter().any(|line| line.contains(unwanted)),
            "unexpected {unwanted:?} in {lines:#?}"
        );
    }
}
