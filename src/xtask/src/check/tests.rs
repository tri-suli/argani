use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::path::Path;

use tempfile::TempDir;

use super::*;
use crate::process::{Captured, System};
use crate::structure::test_repository::TestRepository;

/// Records the commands and answers them from a script. Nothing is started, except the programs in
/// `real`; a recorded `cargo build` leaves a file where Cargo would put the binary.
#[derive(Default)]
pub struct Recorder {
    pub commands: Vec<String>,
    /// The environment variables given to the commands that got some.
    pub variables: Vec<String>,
    /// Command line to captured output; a missing tool has no entry.
    pub outputs: BTreeMap<String, String>,
    /// Command line to exit code, stdout, and stderr, for commands that do not simply succeed.
    pub results: BTreeMap<String, (i32, String, String)>,
    /// Part of the commands that fail.
    pub failing: Option<String>,
    /// A file that every command leaves behind.
    pub writes: Option<(std::path::PathBuf, &'static str)>,
    pub real: Option<&'static str>,
    /// Content of the binaries that `cargo build` leaves.
    pub binary: String,
}

impl Toolbox for Recorder {
    fn output(&mut self, directory: &Path, command: &[&str]) -> Option<Captured> {
        if self.real == command.first().copied() {
            return System.output(directory, command);
        }
        let line = command.join(" ");
        let answer = |code, stdout: &str, stderr: &str| Captured {
            code: Some(code),
            stdout: stdout.into(),
            stderr: stderr.into(),
        };
        if let Some((code, stdout, stderr)) = self.results.get(&line) {
            return Some(answer(*code, stdout, stderr));
        }
        self.outputs.get(&line).map(|stdout| answer(0, stdout, ""))
    }

    fn run_with(&mut self, _: &Path, command: &[&str], variables: &[(&str, &OsStr)]) -> bool {
        let line = command.join(" ");
        let passed = !self
            .failing
            .as_ref()
            .is_some_and(|part| line.contains(part.as_str()));
        if let Some((path, content)) = &self.writes {
            std::fs::write(path, content).unwrap();
        }
        for (name, value) in variables {
            self.variables
                .push(format!("{name}={}", value.to_string_lossy()));
        }
        let after = |flag| {
            let position = command.iter().position(|word| *word == flag)?;
            command.get(position + 1).copied()
        };
        if passed
            && command.starts_with(&["cargo", "build"])
            && let (Some(folder), Some(target)) = (after("--target-dir"), after("--target"))
        {
            let release = Path::new(folder).join(target).join("release");
            std::fs::create_dir_all(&release).unwrap();
            std::fs::write(release.join("argani"), &self.binary).unwrap();
        }
        self.commands.push(line);
        passed
    }
}

pub const METADATA: &str = "cargo metadata --format-version 1 --no-deps";

/// What `cargo metadata` says about a product of `version` that builds into `target`.
pub fn metadata(target: &Path, version: &str) -> String {
    serde_json::json!({
        "target_directory": target,
        "packages": [{"name": "argani", "version": version}],
    })
    .to_string()
}

impl Recorder {
    /// Every tool installed in its pinned version, and the browser installed in `browser`.
    pub fn complete(browser: &Path) -> Self {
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

pub fn frontend() -> TempDir {
    let root = TempDir::new().unwrap();
    std::fs::create_dir_all(root.path().join("src")).unwrap();
    for file in ["package.json", "tsconfig.json"] {
        std::fs::write(root.path().join("src").join(file), "{}").unwrap();
    }
    root
}

pub fn output(root: &Path, stage: Option<&str>, tools: &mut dyn Toolbox) -> (u8, String) {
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
    let mut tools = Recorder::complete(root.path());
    let mut said = Vec::new();
    let passed = run_stage(root.path(), "other", &mut tools, &mut |line| {
        said.push(line)
    });
    assert!(!passed, "{said:?}");
    assert_eq!(said, ["check: stage 'other' is not implemented yet"]);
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
        "{}\n[[test]]\nname = \"end_to_end\"\npath = \"tests/server/feature/end_to_end/main.rs\"\ntest = false\n",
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
        (END_TO_END, "//! Test crate.\n"),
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
    fn output(&mut self, directory: &Path, command: &[&str]) -> Option<Captured> {
        let output = self.command(directory, command).output().ok()?;
        Some(Captured {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    fn run_with(
        &mut self,
        directory: &Path,
        command: &[&str],
        variables: &[(&str, &OsStr)],
    ) -> bool {
        let mut prepared = self.command(directory, command);
        prepared.envs(variables.iter().copied());
        prepared.output().unwrap().status.success()
    }
}

impl Isolated {
    /// Without what an outer `cargo llvm-cov` sets, when these tests run in the `rust-tests` stage.
    fn command(&self, directory: &Path, command: &[&str]) -> std::process::Command {
        let mut prepared = std::process::Command::new(command[0]);
        prepared.args(&command[1..]).current_dir(directory);
        for (name, _) in std::env::vars_os() {
            let text = name.to_string_lossy();
            if text.starts_with("CARGO_LLVM_COV")
                || text.starts_with("__CARGO_LLVM_COV")
                || [
                    "LLVM_PROFILE_FILE",
                    "RUSTFLAGS",
                    "RUSTDOCFLAGS",
                    "RUSTC_WRAPPER",
                    "RUSTC_WORKSPACE_WRAPPER",
                    "CARGO_ENCODED_RUSTFLAGS",
                ]
                .contains(&text.as_ref())
            {
                prepared.env_remove(&name);
            }
        }
        prepared.env("CARGO_TARGET_DIR", &self.0);
        prepared
    }
}

fn stage_result(stage: &str, files: &[(&str, &str)]) -> u8 {
    let root = workspace(files);
    let mut tools = Isolated(root.path().join("target"));
    output(root.path(), Some(stage), &mut tools).0
}

const END_TO_END: &str = "src/tests/server/feature/end_to_end/main.rs";
const CORE: &str = "src/crates/argani-core/src/lib.rs";
const PLATFORM: &str = "src/crates/argani-platform/src/lib.rs";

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

// req: FR-QAS-022 AC 2
#[test]
fn clippy_accepts_an_exception_only_with_its_invariant() {
    for path in [CORE, PLATFORM] {
        for (attribute, result) in [
            ("", EXIT_FAILED),
            ("#[expect(clippy::unwrap_used)]\n", EXIT_FAILED),
            ("#[allow(clippy::unwrap_used)]\n", EXIT_FAILED),
            (
                "#[expect(clippy::unwrap_used, reason = \"the caller checked it\")]\n",
                EXIT_PASSED,
            ),
        ] {
            let code = format!("{attribute}pub fn a(v: Option<u8>) -> u8 {{\n    v.unwrap()\n}}\n");
            assert_eq!(
                stage_result("clippy", &[(path, &code)]),
                result,
                "{path}: {code}"
            );
        }
    }
}

// req: FR-STR-003 AC 8
#[test]
fn a_plain_cargo_test_runs_the_unit_tests_of_every_product_crate() {
    let test = |name: &str| format!("#[cfg(test)]\n#[test]\nfn {name}() {{}}\n");
    let app = format!("//! Test crate.\nfn main() {{}}\n{}", test("of_the_app"));
    let [core, messages, platform] =
        ["of_the_core", "of_the_messages", "of_the_platform"].map(test);
    let root = workspace(&[
        ("src/app/main.rs", &app),
        (CORE, &core),
        ("src/crates/argani-messages/src/lib.rs", &messages),
        (PLATFORM, &platform),
    ]);
    let mut tools = Isolated(root.path().join("target"));

    let text = tools
        .capture(&root.path().join("src"), &["cargo", "test"])
        .unwrap();

    for name in ["app", "core", "messages", "platform"] {
        assert!(
            text.contains(&format!("test of_the_{name} ... ok")),
            "{name}: {text}"
        );
    }
}

/// A run is decided by the root and the arguments that `xtask` gets, so these are compared.
// req: FR-STR-009 AC 16
#[test]
fn a_check_from_any_folder_is_the_same_check() {
    let shows = "//! Test crate.\nfn main() {\n    let arguments: Vec<_> = std::env::args().skip(1).collect();\n    println!(\"{} {arguments:?}\", std::env::var(\"CARGO_MANIFEST_DIR\").unwrap());\n}\n";
    let root = workspace(&[
        ("src/xtask/src/main.rs", shows),
        (
            ".cargo/config.toml",
            include_str!("../../../../.cargo/config.toml"),
        ),
        (
            "src/.cargo/config.toml",
            include_str!("../../../.cargo/config.toml"),
        ),
    ]);
    let top = root.path().canonicalize().unwrap();
    let mut tools = Isolated(top.join("target"));

    for folder in ["", "src", "src/crates/argani-core"] {
        let text = tools
            .capture(&top.join(folder), &["cargo", "xtask", "check"])
            .unwrap();

        let (manifest_directory, arguments) = text.trim_end().split_once(' ').unwrap();
        let found = repository_root(Some(OsStr::new(manifest_directory))).unwrap();
        assert_eq!(found.canonicalize().unwrap(), top, "{folder}");
        assert_eq!(arguments, "[\"check\"]", "{folder}");
    }
}

// req: FR-TEC-019 AC 1, FR-TEC-019 AC 2, FR-TEC-019 AC 4
#[test]
fn clippy_restricts_unsafe_code_per_crate() {
    // The code breaks no other lint, so only the level of `unsafe_code` can reject it.
    let documented = "pub fn stop() {\n    // SAFETY: the callers never run it.\n    unsafe { std::hint::unreachable_unchecked() }\n}\n";
    let expected = documented.replace(
        "    unsafe",
        "    #[expect(unsafe_code, reason = \"test input\")]\n    unsafe",
    );
    let undocumented = expected.replace("    // SAFETY: the callers never run it.\n", "");
    for (path, code, result) in [
        (CORE, documented, EXIT_FAILED),
        (CORE, &expected, EXIT_FAILED),
        (PLATFORM, documented, EXIT_FAILED),
        (PLATFORM, &expected, EXIT_PASSED),
        (PLATFORM, &undocumented, EXIT_FAILED),
    ] {
        assert_eq!(
            stage_result("clippy", &[(path, code)]),
            result,
            "{path}: {code}"
        );
    }
}

// req: FR-STR-009 AC 7
#[test]
fn clippy_covers_the_end_to_end_target() {
    let warning = "#[test]\nfn a() {\n    let unused = 1;\n}\n";
    assert_eq!(
        stage_result("clippy", &[(END_TO_END, warning)]),
        EXIT_FAILED
    );
}

// req: FR-STR-009 AC 8, FR-STR-008 AC 9, FR-STR-009 AC 15
#[test]
fn only_the_end_to_end_stage_runs_the_end_to_end_target() {
    // The entry points are marked, so that the tiny workspace meets the coverage threshold.
    let entry = "//! Test crate.\nfn main() {} // coverage: excluded - entry point\n";
    let failing =
        "#[test]\nfn fails() {\n    assert!(std::env::args().count() == 0, \"on purpose\");\n}\n";
    // Lines that run, since a report without a measured line fails.
    let tested = "pub fn one() -> u8 {\n    1\n}\n\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn one() {\n        assert_eq!(super::one(), 1);\n    }\n}\n";
    let root = workspace(&[
        (CORE, tested),
        ("src/app/main.rs", entry),
        ("src/xtask/src/main.rs", entry),
        (END_TO_END, failing),
    ]);
    let mut tools = Isolated(root.path().join("target"));
    let (code, text) = output(root.path(), Some("rust-tests"), &mut tools);
    assert_eq!(code, EXIT_PASSED, "{text}");
    // One entry point in a default member and one in xtask: the report covers the whole workspace.
    assert!(text.contains(", 2 excluded)"), "{text}");

    let source = root.path().join("src");
    let separate = [
        "cargo",
        "test",
        "--package",
        "argani",
        "--test",
        "end_to_end",
    ];
    assert!(!tools.run(&source, &separate));

    let documented = "//! Test crate.\n\n/// ```\n/// assert!(false, \"documentation test\");\n/// ```\npub fn documented() {}\n";
    std::fs::write(root.path().join(CORE), documented).unwrap();
    let (code, text) = output(root.path(), Some("rust-tests"), &mut tools);
    assert_eq!(code, EXIT_FAILED, "{text}");
}

// req: FR-STR-008 AC 8
#[test]
fn an_end_to_end_test_without_the_binary_fails_with_the_way_out() {
    let root = workspace(&[(
        END_TO_END,
        include_str!("../../../tests/server/feature/end_to_end/main.rs"),
    )]);
    let tools = Isolated(root.path().join("target"));
    let result = tools
        .command(
            &root.path().join("src"),
            &[
                "cargo",
                "test",
                "--package",
                "argani",
                "--test",
                "end_to_end",
            ],
        )
        .env_remove("ARGANI_TEST_BINARY")
        .output()
        .unwrap();

    let text = String::from_utf8_lossy(&result.stdout);
    assert!(!result.status.success(), "{text}");
    assert!(
        text.contains(
            "ARGANI_TEST_BINARY is not set; run 'cargo xtask check --stage end-to-end-tests'"
        ),
        "{text}"
    );

    // A binary of this version for another target is not the one that was built.
    let other = root.path().join("argani");
    let script = format!(
        "#!/bin/sh\necho 'argani {} other-target'\n",
        env!("CARGO_PKG_VERSION")
    );
    std::fs::write(&other, script).unwrap();
    let executable = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(&other, executable).unwrap();
    let result = tools
        .command(
            &root.path().join("src"),
            &[
                "cargo",
                "test",
                "--package",
                "argani",
                "--test",
                "end_to_end",
            ],
        )
        .env("ARGANI_TEST_BINARY", &other)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&result.stdout);
    assert!(!result.status.success(), "{text}");
    assert!(text.contains("other-target"), "{text}");
}

#[test]
fn office_tests_run_vitest_after_the_packages_are_installed() {
    let root = frontend();
    let mut tools = Recorder::complete(root.path());
    let (code, text) = output(root.path(), Some("office-tests"), &mut tools);
    assert_eq!(code, EXIT_PASSED, "{text}");
    assert_eq!(tools.commands, ["npm ci", "npx --no-install vitest run"]);
    assert!(
        text.contains("office-tests: not checked before release phase 5: "),
        "{text}"
    );
}

/// A repository and tools with which every stage that runs commands passes.
fn everything() -> (TempDir, Recorder) {
    let root = frontend();
    // The real path, as the repository root of a run is.
    let tools = working_tools(&root.path().canonicalize().unwrap());
    (root, tools)
}

/// Adds to the repository in `top` the files that those stages need and it does not have.
fn working_tools(top: &Path) -> Recorder {
    let source = top.join("src");
    let target = source.join("target");
    for (path, content) in [
        ("src/Cargo.toml", "[[test]]\nname = \"end_to_end\"\n"),
        ("src/package-lock.json", "{\"packages\": {}}"),
        ("src/tests/server/fuzz/Cargo.toml", ""),
        ("src/launcher/argani.sh", ""),
        ("src/target/release/argani", ""),
        ("src/target/release-distribution/release/argani", ""),
    ] {
        let file = top.join(path);
        if !file.exists() {
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(file, content).unwrap();
        }
    }
    let mut tools = Recorder::complete(top);
    let mut outputs = vec![
        (METADATA.to_owned(), metadata(&target, "1.0.0-dev")),
        (
            format!("{METADATA} --manifest-path Cargo.toml"),
            r#"{"packages": [{"name": "argani"}]}"#.into(),
        ),
        (
            format!("{METADATA} --manifest-path tests/server/fuzz/Cargo.toml"),
            r#"{"packages": [{"name": "fuzz"}]}"#.into(),
        ),
        (
            "cargo metadata --format-version 1 --locked".into(),
            r#"{"packages": [{"id": "a", "name": "argani"}], "resolve": {"nodes": [{"id": "a"}]}}"#
                .into(),
        ),
        (
            "cargo llvm-cov report --workspace --json".into(),
            r#"{"data": [{"files": [{"filename": "a.rs", "segments": [[1, 1, 1, true, true, false], [2, 2, 0, false, false, false]]}]}]}"#
                .into(),
        ),
    ];
    for binary in ["release/argani", "release-distribution/release/argani"] {
        let binary = target.join(binary).display().to_string();
        for (command, output) in [
            ("readelf -d", ""),
            ("readelf -l", ""),
            ("otool -L", ""),
            ("otool -l", "minos 11.0"),
        ] {
            outputs.push((format!("{command} {binary}"), output.into()));
        }
        outputs.push((format!("{binary} --version"), "argani 1.0.0-dev t".into()));
    }
    tools.outputs.extend(outputs);
    for folder in [".", "plugins/argani"] {
        let clean = r#"{"success": true, "manifest": {}, "contents": []}"#;
        tools.results.insert(
            format!("claude plugin validate --json {folder}"),
            (0, clean.into(), String::new()),
        );
    }
    tools.binary = "binary".into();
    tools
}

// req: FR-STR-009 AC 1
#[test]
fn a_complete_run_shows_every_stage_in_order_and_then_that_it_passed() {
    let repository = TestRepository::new();
    let top = repository.path().canonicalize().unwrap();
    repository.write("src/package-lock.json", "{\"packages\": {}}\n");
    repository.write(
        "src/xtask/data/requirements.json",
        r#"{"schemaVersion": 1, "packageVersion": "2.0.0", "items": [], "checklist": []}"#,
    );
    let mut tools = working_tools(&top);
    tools.outputs.insert(
        "cargo metadata --no-deps --format-version 1".into(),
        metadata(&top.join("src/target"), "1.0.0-dev"),
    );
    repository.git(&["add", "."]);
    repository.git(&["commit", "--quiet", "-m", "chore: initialize repository"]);
    // The base of a pull request, when this test runs in the check of one.
    if let Some(base) = std::env::var("GITHUB_BASE_REF")
        .ok()
        .filter(|base| !base.is_empty())
    {
        repository.git(&["update-ref", &format!("refs/remotes/origin/{base}"), "HEAD"]);
    }

    let (code, text) = output(&top, None, &mut tools);

    assert_eq!(code, EXIT_PASSED, "{text}");
    let shown: Vec<&str> = text
        .lines()
        .filter_map(|line| {
            let (stage, seconds) = line.split_once(": passed in ")?;
            seconds.strip_suffix(" s")?.parse::<f64>().ok()?;
            Some(stage)
        })
        .collect();
    let expected = [
        "structure",
        "format",
        "clippy",
        "typescript",
        "dependencies",
        "rust-tests",
        "office-tests",
        "build",
        "plugin-validation",
        "end-to-end-tests",
        "traceability",
    ];
    assert_eq!(shown, expected, "{text}");
    assert_eq!(text.lines().last(), Some("check passed"));
}

/// The outcome of one stage in the repository of `everything`, after `change`.
fn staged(stage: Option<&str>, change: impl FnOnce(&Path, &mut Recorder)) -> (u8, String) {
    let (root, mut tools) = everything();
    let top = root.path().canonicalize().unwrap();
    change(&top, &mut tools);
    output(&top, stage, &mut tools)
}

// req: FR-STR-009 AC 6, FR-TEC-016 AC 1
#[test]
fn each_command_of_a_stage_decides_its_outcome() {
    let stages: [(&str, &[&str]); 9] = [
        ("format", &["cargo fmt --check"]),
        (
            "clippy",
            &["--workspace --all-targets", "--test end_to_end"],
        ),
        ("typescript", &["tsc --noEmit"]),
        (
            "dependencies",
            &[
                "--workspace check",
                "tests/server/fuzz/Cargo.toml check",
                "npm audit --package-lock-only --include=dev --include=optional --include=peer --offline=false --audit-level=low",
            ],
        ),
        (
            "rust-tests",
            &[
                "cargo llvm-cov --workspace --locked",
                "cargo test --workspace --doc",
                "cargo llvm-cov report --workspace --json",
            ],
        ),
        ("office-tests", &["vitest run"]),
        (
            "build",
            &[
                "vite build",
                "cargo build",
                "--features release-distribution",
            ],
        ),
        (
            "plugin-validation",
            &[
                "claude plugin validate --json .",
                "claude plugin validate --json plugins/argani",
            ],
        ),
        (
            "end-to-end-tests",
            &["--test end_to_end", "npx --no-install playwright test"],
        ),
    ];
    for (stage, commands) in stages {
        let (code, text) = staged(Some(stage), |_, _| {});
        assert_eq!(code, EXIT_PASSED, "{stage}: {text}");
        for command in commands {
            let (code, text) = staged(Some(stage), |_, tools| {
                // A command whose output is read fails by having none.
                let captured = tools.outputs.remove(*command).is_some()
                    || tools.results.remove(*command).is_some();
                if !captured {
                    tools.failing = Some((*command).into());
                }
            });
            assert_eq!(
                code, EXIT_FAILED,
                "{stage} with '{command}' failing: {text}"
            );
        }
    }
}

#[test]
fn a_command_that_exits_with_a_failure_has_not_run_successfully() {
    let here = Path::new(".");
    assert!(System.run(here, &["true"]));
    assert!(!System.run(here, &["false"]));
    assert_eq!(System.capture(here, &["false"]), None);
}

// req: FR-QAS-004 AC 2
#[test]
fn the_stages_that_run_tests_leave_the_sample_projects_as_they_were() {
    for (stage, checked) in [
        (Some("rust-tests"), true),
        (Some("end-to-end-tests"), true),
        (Some("format"), false),
    ] {
        let (code, text) = staged(stage, |top, tools| {
            std::fs::create_dir_all(top.join("sample-projects/a")).unwrap();
            std::fs::write(top.join("sample-projects/a/notes"), "before").unwrap();
            tools.writes = Some((top.join("sample-projects/a/notes"), "after"));
        });
        assert_eq!(code == EXIT_FAILED, checked, "{stage:?}: {text}");
        let message = "check: the tests changed 'sample-projects/a/notes'";
        assert_eq!(text.contains(message), checked, "{stage:?}: {text}");
    }
}

#[test]
fn notices_added_removed_and_made_executable_files() {
    let root = TempDir::new().unwrap();
    for name in ["removed", "mode", "same"] {
        std::fs::write(root.path().join(name), "").unwrap();
    }
    let before = sample_projects::snapshot(root.path());
    std::fs::remove_file(root.path().join("removed")).unwrap();
    std::fs::create_dir(root.path().join("added")).unwrap();
    let executable = std::os::unix::fs::PermissionsExt::from_mode(0o755);
    std::fs::set_permissions(root.path().join("mode"), executable).unwrap();

    let changed = sample_projects::changed(&before, &sample_projects::snapshot(root.path()));

    let expected = ["added", "mode", "removed"].map(std::path::PathBuf::from);
    assert_eq!(changed, expected);
}

#[test]
fn takes_the_repository_root_from_the_environment_of_the_run() {
    let crate_folder = OsStr::new("/clone/src/xtask");
    assert_eq!(
        repository_root(Some(crate_folder)),
        Some(Path::new("/clone"))
    );
    assert_eq!(repository_root(None), None);
}
