use std::process::Command;

use tempfile::TempDir;

use super::*;
use crate::check::tests::{METADATA, Recorder, frontend, metadata, output};

/// A repository with the real `.gitignore` and a launcher, ready to be built into.
fn repository() -> TempDir {
    let root = frontend();
    std::fs::write(
        root.path().join(".gitignore"),
        include_str!("../../../../.gitignore"),
    )
    .unwrap();
    std::fs::create_dir_all(root.path().join("src/launcher")).unwrap();
    std::fs::write(
        root.path().join("src/launcher/argani.sh"),
        "#!/bin/sh\nlauncher\n",
    )
    .unwrap();
    git(&root, &["init", "--quiet"]);
    git(&root, &["add", "."]);
    root
}

fn git(root: &TempDir, arguments: &[&str]) -> String {
    let output = Command::new("git")
        .args(arguments)
        .current_dir(root.path())
        .output()
        .unwrap();
    String::from_utf8(output.stdout).unwrap()
}

fn tools(root: &Path, version: &str) -> Recorder {
    let mut tools = Recorder::complete(root);
    let target = root.join("src/target");
    tools
        .outputs
        .insert(METADATA.into(), metadata(&target, "1.0.0-dev"));
    for binary in ["release/argani", "release-distribution/release/argani"] {
        let binary = target.join(binary).display().to_string();
        tools.outputs.insert(
            format!("{binary} --version"),
            format!("argani {version} {}\n", local_target().unwrap()),
        );
        for (command, output) in [
            ("readelf -d", "There is no dynamic section in this file.\n"),
            ("readelf -l", "Program Headers:\n  LOAD\n"),
            (
                "otool -L",
                "argani:\n\t/usr/lib/libSystem.B.dylib (current version 1)\n",
            ),
            (
                "otool -l",
                "cmd LC_BUILD_VERSION\n    minos 11.0\n      sdk 15.0\n",
            ),
        ] {
            tools
                .outputs
                .insert(format!("{command} {binary}"), output.into());
        }
    }
    tools.binary = "binary".into();
    tools
}

// req: FR-STR-005 AC 7
#[test]
fn build_leaves_the_launcher_and_the_binary_in_the_plugin() {
    let root = repository();
    let mut tools = tools(root.path(), "1.0.0-dev");

    assert_eq!(command(root.path(), Kind::Local, &mut tools), EXIT_PASSED);

    assert_eq!(
        tools.commands[..2],
        ["npm ci", "npx --no-install vite build"]
    );
    let native = root.path().join("plugins/argani/native");
    let read = |path: PathBuf| std::fs::read_to_string(path).unwrap();
    assert_eq!(read(native.join("argani")), "#!/bin/sh\nlauncher\n");
    let binary = native.join(local_target().unwrap()).join("argani");
    assert_eq!(read(binary), "binary");
    // Only the files that were there before the build are known to git.
    let status = git(&root, &["status", "--porcelain", "--untracked-files=all"]);
    assert!(
        status.lines().all(|line| line.starts_with("A ")),
        "{status}"
    );
}

#[test]
fn release_build_marks_the_binary_and_keeps_it_apart() {
    let root = repository();
    let mut tools = tools(root.path(), "1.0.0-dev");

    assert_eq!(
        command(root.path(), Kind::Distribution, &mut tools),
        EXIT_PASSED
    );

    let folder = root.path().join("src/target/release-distribution");
    assert_eq!(
        tools.commands[2],
        format!(
            "cargo build --release --locked --package argani --target {} --target-dir {} --features release-distribution",
            local_target().unwrap(),
            folder.display()
        )
    );
    assert!(folder.join("release/argani").is_file());
    assert!(!root.path().join("plugins").exists());
}

// req: FR-STR-009 AC 11
#[test]
fn the_build_stage_builds_both_binaries_without_installing_again() {
    let root = repository();
    let mut tools = tools(root.path(), "1.0.0-dev");

    let (code, text) = output(root.path(), Some("build"), &mut tools);

    assert_eq!(code, EXIT_PASSED, "{text}");
    let installs = tools.commands.iter().filter(|command| *command == "npm ci");
    assert_eq!(installs.count(), 1);
    assert_eq!(tools.commands[0], "npm ci");
    let builds = tools
        .commands
        .iter()
        .filter(|c| c.starts_with("cargo build"));
    assert_eq!(builds.count(), 2);
}

// req: FR-REL-006 AC 1
#[test]
fn the_build_stage_compares_the_version_of_the_binaries_with_the_source() {
    let root = repository();
    let mut tools = tools(root.path(), "0.9.0");

    let (code, text) = output(root.path(), Some("build"), &mut tools);

    assert_eq!(code, EXIT_FAILED, "{text}");
    assert!(
        text.contains("build: 'src/target/release/argani --version' reports version '0.9.0' but src/Cargo.toml has '1.0.0-dev'"),
        "{text}"
    );
}

// req: NFR-QAS-007
#[test]
fn the_build_stage_rejects_the_test_interface_in_a_release_binary() {
    let root = repository();
    let mut tools = tools(root.path(), "1.0.0-dev");
    tools.binary = "\0ARGANI_TEST_CLOCK_FILE\0".into();

    let (code, text) = output(root.path(), Some("build"), &mut tools);

    assert_eq!(code, EXIT_FAILED, "{text}");
    assert!(
        text.contains("'src/target/release/argani' contains the test interface"),
        "{text}"
    );
}

const BINARY: &str = "src/target/release-distribution/release/argani";

/// The `build` stage with one answer about the distribution binary replaced, or removed.
fn build_stage(command: &str, answer: Option<&str>) -> (u8, String) {
    let root = repository();
    let mut tools = tools(root.path(), "1.0.0-dev");
    let binary = root.path().join(BINARY).display().to_string();
    let key = command.replace("{}", &binary);
    match answer {
        Some(answer) => tools.outputs.insert(key, answer.into()),
        None => tools.outputs.remove(&key),
    };
    output(root.path(), Some("build"), &mut tools)
}

// req: FR-REL-006 AC 1
#[test]
fn the_build_stage_checks_the_distribution_binary_too() {
    let (code, text) = build_stage("{} --version", Some("argani 0.9.0 x"));
    assert_eq!(code, EXIT_FAILED, "{text}");
    assert!(
        text.contains(&format!("'{BINARY} --version' reports version '0.9.0'")),
        "{text}"
    );
}

// req: FR-TEC-003 AC 2
#[cfg(target_os = "linux")]
#[test]
fn the_build_stage_rejects_a_binary_that_needs_the_dynamic_loader() {
    for (command, answer, part) in [
        (
            "readelf -d {}",
            Some(" 0x0001 (NEEDED)  Shared library: [libc.so.6]\n"),
            "(NEEDED)",
        ),
        (
            "readelf -l {}",
            Some("  INTERP  0x318\n      [Requesting program interpreter: /lib64/ld.so]\n"),
            "INTERP",
        ),
        ("readelf -d {}", None, "'readelf -d' failed"),
        ("readelf -l {}", None, "'readelf -l' failed"),
    ] {
        let (code, text) = build_stage(command, answer);
        assert_eq!(code, EXIT_FAILED, "{text}");
        assert!(text.contains(part), "{part}: {text}");
    }
}

// req: FR-TEC-003 AC 3
#[test]
fn a_macos_binary_uses_only_system_libraries_and_runs_on_macos_11() {
    const SYSTEM: &str = "argani:\n\t/usr/lib/libSystem.B.dylib (compatibility version 1.0.0)\n\t/System/Library/Frameworks/Security.framework/Versions/A/Security (compatibility version 1.0.0)\n";
    let judged = |libraries: Option<&str>, commands: Option<&str>| {
        let mut tools = Recorder::default();
        for (command, answer) in [
            ("otool -L argani", libraries),
            ("otool -l argani", commands),
        ] {
            if let Some(answer) = answer {
                tools.outputs.insert(command.into(), answer.into());
            }
        }
        let mut say = |_: String| {};
        links(
            Path::new("."),
            "argani",
            "x86_64-apple-darwin",
            "argani",
            &mut tools,
            &mut say,
        )
    };
    for minimum in [
        "    minos 11.0\n",
        "      cmd LC_VERSION_MIN_MACOSX\n  version 11.0\n",
    ] {
        assert!(judged(Some(SYSTEM), Some(minimum)), "{minimum}");
    }
    let minimum = Some("    minos 11.0\n");
    let foreign =
        format!("{SYSTEM}\t/opt/homebrew/lib/libz.1.dylib (compatibility version 1.0.0)\n");
    assert!(!judged(Some(&foreign), minimum));
    assert!(!judged(None, minimum));
    assert!(!judged(Some(SYSTEM), None));
    assert!(!judged(Some(SYSTEM), Some("    minos 14.0\n")));
    assert!(!judged(Some(SYSTEM), Some("Load command 0\n")));
}
