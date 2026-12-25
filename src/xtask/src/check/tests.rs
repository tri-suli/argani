use std::collections::BTreeMap;
use std::path::Path;

use tempfile::TempDir;

use super::*;
use crate::process::System;

/// Records the commands and answers them from a script; nothing is started.
#[derive(Default)]
struct Recorder {
    commands: Vec<String>,
    /// Command line to captured output; a missing tool has no entry.
    outputs: BTreeMap<String, String>,
    /// Prefix of the commands that fail.
    failing: Option<String>,
}

impl Toolbox for Recorder {
    fn capture(&mut self, _: &Path, command: &[&str]) -> Option<String> {
        self.outputs.get(&command.join(" ")).cloned()
    }

    fn run(&mut self, _: &Path, command: &[&str]) -> bool {
        let line = command.join(" ");
        let passed = !self
            .failing
            .as_ref()
            .is_some_and(|prefix| line.starts_with(prefix));
        self.commands.push(line);
        passed
    }
}

impl Recorder {
    /// Every tool installed in its pinned version, and the browser installed in `browser`.
    fn complete(browser: &Path) -> Self {
        let mut recorder = Self::default();
        for (command, output) in [
            ("git rev-parse --show-toplevel", "/repository"),
            ("rustc --version", "rustc 1.101.0 (abc 2026-12-16)"),
            ("node --version", "v24.14.1"),
            ("cargo-deny --version", "cargo-deny 0.22.3"),
            ("cargo llvm-cov --version", "cargo-llvm-cov 0.9.4"),
            ("claude --version", "2.1.358 (Claude Code)"),
        ] {
            recorder.outputs.insert(command.into(), output.into());
        }
        recorder.outputs.insert(
            "npx --no-install playwright install --dry-run --only-shell chromium".into(),
            format!(
                "browser: chromium\n  Install location:    {}\n",
                browser.display()
            ),
        );
        recorder
    }
}

fn frontend() -> TempDir {
    let root = TempDir::new().unwrap();
    std::fs::create_dir_all(root.path().join("src")).unwrap();
    for file in ["package.json", "tsconfig.json"] {
        std::fs::write(root.path().join("src").join(file), "{}").unwrap();
    }
    root
}

fn output(root: &Path, stage: Option<&str>, tools: &mut dyn Toolbox) -> (u8, String) {
    let mut out = Vec::new();
    let code = run(root, stage, tools, &mut out);
    (code, String::from_utf8(out).unwrap())
}

// req: FR-TEC-018 AC 1, FR-STR-009 AC 10
#[test]
fn stops_on_another_tool_version() {
    let root = frontend();
    let mut tools = Recorder::complete(root.path());
    tools
        .outputs
        .insert("cargo-deny --version".into(), "cargo-deny 0.1.0".into());
    let (code, text) = output(root.path(), None, &mut tools);
    assert_eq!(code, EXIT_CANNOT_RUN);
    assert_eq!(
        text,
        "check: tool 'cargo-deny' is version '0.1.0' but '0.22.3' is required; install '0.22.3' or update src/xtask/data/tool-versions.toml\n"
    );
}

// req: FR-TEC-018 AC 2, FR-STR-009 AC 12
#[test]
fn stops_on_another_node_major_version_before_any_stage() {
    let root = frontend();
    for stage in [None, Some("office-tests")] {
        let mut tools = Recorder::complete(root.path());
        tools
            .outputs
            .insert("node --version".into(), "v22.14.0".into());
        let (code, text) = output(root.path(), stage, &mut tools);
        assert_eq!(code, EXIT_CANNOT_RUN);
        assert!(
            text.starts_with("check: tool 'node' is version '22.14.0' but '24.14' is required"),
            "{text}"
        );
        assert!(tools.commands.is_empty());
    }
}

// req: FR-STR-009 AC 10
#[test]
fn stops_when_a_tool_is_not_installed() {
    let root = frontend();
    let mut tools = Recorder::complete(root.path());
    tools.outputs.remove("claude --version");
    let (code, text) = output(root.path(), Some("plugin-validation"), &mut tools);
    assert_eq!(code, EXIT_CANNOT_RUN);
    assert!(
        text.starts_with("check: required tool 'claude-code' is not installed"),
        "{text}"
    );
}

// req: FR-STR-009 AC 17
#[test]
fn does_not_require_the_tools_of_the_nightly_suite() {
    let root = frontend();
    let mut tools = Recorder::complete(root.path());
    // The recorder knows neither cargo-fuzz nor a nightly toolchain, and every stage is selected.
    let (code, text) = output(root.path(), None, &mut tools);
    assert_eq!(code, EXIT_FAILED, "{text}");
    assert!(text.contains("structure: failed in"), "{text}");
}

// req: FR-STR-009 AC 11
#[test]
fn installs_the_node_packages_once_before_typescript() {
    let root = frontend();
    let mut tools = Recorder::complete(root.path());
    let (code, text) = output(root.path(), Some("typescript"), &mut tools);
    assert_eq!(code, EXIT_PASSED, "{text}");
    assert_eq!(tools.commands, ["npm ci", "npx --no-install tsc --noEmit"]);
    assert!(text.starts_with("typescript: passed in "), "{text}");
    assert!(text.ends_with(" s\ncheck passed\n"), "{text}");
}

// req: FR-STR-009 AC 11
#[test]
fn stops_when_the_package_installation_fails() {
    let root = frontend();
    let mut tools = Recorder::complete(root.path());
    tools.failing = Some("npm ci".into());
    let (code, text) = output(root.path(), Some("typescript"), &mut tools);
    assert_eq!(code, EXIT_CANNOT_RUN);
    assert!(
        text.starts_with("check: preparation step 'npm ci' failed"),
        "{text}"
    );
}

// req: FR-STR-009 AC 18
#[test]
fn stops_when_the_browser_is_not_installed() {
    let root = frontend();
    let mut tools = Recorder::complete(&root.path().join("absent"));
    let (code, text) = output(root.path(), None, &mut tools);
    assert_eq!(code, EXIT_CANNOT_RUN);
    assert!(
        text.starts_with("check: Playwright browser is not installed"),
        "{text}"
    );
}

// req: FR-TEC-016 AC 1, FR-STR-009 AC 6
#[test]
fn stops_at_the_first_failed_stage() {
    let root = TempDir::new().unwrap();
    std::process::Command::new("git")
        .args(["init", "--quiet"])
        .current_dir(root.path())
        .status()
        .unwrap();
    let mut tools = Recorder::complete(root.path());
    let (code, text) = output(root.path(), None, &mut tools);
    assert_eq!(code, EXIT_FAILED);
    assert!(
        text.ends_with("check failed at stage 'structure'\n"),
        "{text}"
    );
    assert!(!text.contains("format:"), "{text}");
}

// req: FR-STR-009
#[test]
fn never_passes_a_stage_that_is_not_implemented() {
    let root = frontend();
    for stage in [
        "dependencies",
        "rust-tests",
        "office-tests",
        "build",
        "plugin-validation",
        "end-to-end-tests",
        "traceability",
    ] {
        let mut tools = Recorder::complete(root.path());
        let (code, text) = output(root.path(), Some(stage), &mut tools);
        assert_eq!(code, EXIT_FAILED, "{stage}: {text}");
        assert!(
            text.contains(&format!("check: stage '{stage}' is not implemented yet")),
            "{text}"
        );
        assert!(!text.contains("passed"), "{text}");
    }
}

// req: FR-STR-001
#[test]
fn cannot_run_outside_a_git_repository_or_with_an_unknown_stage() {
    let root = TempDir::new().unwrap();
    let (code, text) = output(root.path(), Some("structure"), &mut System);
    assert_eq!(code, EXIT_CANNOT_RUN);
    assert!(
        text.starts_with("structure: not a git repository"),
        "{text}"
    );
    let (code, _) = output(root.path(), Some("unknown"), &mut System);
    assert_eq!(code, EXIT_CANNOT_RUN);
}

/// A manifest of this repository without its dependencies and test targets.
fn real(manifest: &str) -> toml::Table {
    let mut table: toml::Table = toml::from_str(manifest).unwrap();
    for key in [
        "dependencies",
        "dev-dependencies",
        "build-dependencies",
        "test",
    ] {
        table.remove(key);
    }
    table
}

/// A workspace with the manifests of this repository, checked with the real Cargo.
fn workspace(files: &[(&str, &str)]) -> TempDir {
    let root = TempDir::new().unwrap();
    let text = |table: toml::Table| toml::to_string(&table).unwrap();
    let manifest = format!(
        "{}\n[[test]]\nname = \"end_to_end\"\npath = \"tests/end_to_end.rs\"\ntest = false\n",
        text(real(include_str!("../../../Cargo.toml")))
    );
    let core = text(real(include_str!("../../../crates/argani-core/Cargo.toml")));
    let messages = text(real(include_str!(
        "../../../crates/argani-messages/Cargo.toml"
    )));
    let platform = text(real(include_str!(
        "../../../crates/argani-platform/Cargo.toml"
    )));
    let xtask = text(real(include_str!("../../Cargo.toml")));
    let base = [
        (
            "rust-toolchain.toml",
            include_str!("../../../../rust-toolchain.toml"),
        ),
        ("src/clippy.toml", include_str!("../../../clippy.toml")),
        ("src/Cargo.toml", manifest.as_str()),
        ("src/app/main.rs", "//! Test crate.\nfn main() {}\n"),
        ("src/crates/argani-messages/Cargo.toml", messages.as_str()),
        ("src/crates/argani-messages/src/lib.rs", "//! Test crate.\n"),
        ("src/xtask/Cargo.toml", xtask.as_str()),
        ("src/xtask/src/main.rs", "//! Test crate.\nfn main() {}\n"),
        ("src/tests/end_to_end.rs", "//! Test crate.\n"),
        ("src/crates/argani-core/Cargo.toml", core.as_str()),
        ("src/crates/argani-core/src/lib.rs", "//! Test crate.\n"),
        ("src/crates/argani-platform/Cargo.toml", platform.as_str()),
        ("src/crates/argani-platform/src/lib.rs", "//! Test crate.\n"),
    ];
    for (path, content) in base.iter().chain(files) {
        let file = root.path().join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    for arguments in [["init", "--quiet"].as_slice(), &["add", "."]] {
        std::process::Command::new("git")
            .args(arguments)
            .current_dir(root.path())
            .status()
            .unwrap();
    }
    let lock = std::process::Command::new("cargo")
        .args(["generate-lockfile", "--offline", "--quiet"])
        .current_dir(root.path().join("src"))
        .status()
        .unwrap();
    assert!(lock.success());
    root
}

/// Real commands with a target directory of their own: temporary workspaces have identical package
/// fingerprints, so a shared one would replay the result of another test.
struct Isolated(std::path::PathBuf);

impl Toolbox for Isolated {
    fn capture(&mut self, directory: &Path, command: &[&str]) -> Option<String> {
        System.capture(directory, command)
    }

    fn run(&mut self, directory: &Path, command: &[&str]) -> bool {
        std::process::Command::new(command[0])
            .args(&command[1..])
            .current_dir(directory)
            .env("CARGO_TARGET_DIR", &self.0)
            .output()
            .unwrap()
            .status
            .success()
    }
}

fn stage_result(stage: &str, files: &[(&str, &str)]) -> u8 {
    let root = workspace(files);
    let mut tools = Isolated(root.path().join("target"));
    output(root.path(), Some(stage), &mut tools).0
}

const CORE: &str = "src/crates/argani-core/src/lib.rs";
const PLATFORM: &str = "src/crates/argani-platform/src/lib.rs";
const UNSAFE: &str = "pub fn read(p: *const u8) -> u8 {\n    unsafe { *p }\n}\n";

// req: FR-TEC-014 AC 2
#[test]
fn the_format_stage_covers_every_member_crate() {
    assert_eq!(stage_result("format", &[]), EXIT_PASSED);
    assert_eq!(
        stage_result("format", &[(CORE, "pub fn  a( ) {}\n")]),
        EXIT_FAILED
    );
}

// req: FR-TEC-014 AC 1, FR-TEC-019 AC 3
#[test]
fn clippy_rejects_unwrap_outside_tests() {
    let tested = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn a() {\n        u8::try_from(std::env::args().count()).unwrap();\n    }\n}\n";
    assert_eq!(stage_result("clippy", &[(CORE, tested)]), EXIT_PASSED);
    let product = "pub fn a(v: Option<u8>) -> u8 {\n    v.unwrap()\n}\n";
    assert_eq!(stage_result("clippy", &[(CORE, product)]), EXIT_FAILED);
}

// req: FR-TEC-019 AC 1, FR-TEC-019 AC 2, FR-TEC-019 AC 4
#[test]
fn clippy_restricts_unsafe_code_per_crate() {
    assert_eq!(stage_result("clippy", &[(CORE, UNSAFE)]), EXIT_FAILED);
    let allowed = "pub fn read(p: *const u8) -> u8 {\n    // SAFETY: the caller passes a valid pointer.\n    #[expect(unsafe_code, reason = \"the pointer is valid\")]\n    unsafe {\n        *p\n    }\n}\n";
    let undocumented = allowed.replace("    // SAFETY: the caller passes a valid pointer.\n", "");
    let allow = "#![expect(clippy::not_unsafe_ptr_arg_deref, reason = \"test input\")]\n";
    assert_eq!(
        stage_result("clippy", &[(PLATFORM, &format!("{allow}{allowed}"))]),
        EXIT_PASSED
    );
    assert_eq!(
        stage_result("clippy", &[(PLATFORM, &format!("{allow}{undocumented}"))]),
        EXIT_FAILED
    );
}

// req: FR-STR-009 AC 7
#[test]
fn clippy_covers_the_end_to_end_target() {
    let warning = "#[test]\nfn a() {\n    let unused = 1;\n}\n";
    assert_eq!(
        stage_result("clippy", &[("src/tests/end_to_end.rs", warning)]),
        EXIT_FAILED
    );
}
