//! What the package launcher does, shown by running `src/launcher/argani.sh` in a temporary package
//! with a stand-in `uname` on PATH.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use argani_messages::{Body, Key, Language, entry, fill, key};
use tempfile::TempDir;

const SOURCE: &str = include_str!("../../../launcher/argani.sh");
const SUPPORTED: &str = "Linux x86_64, Linux aarch64, macOS x86_64, macOS aarch64";
const TARGETS: [(&str, &str); 5] = [
    ("Linux x86_64", "x86_64-unknown-linux-musl"),
    ("Linux aarch64", "aarch64-unknown-linux-musl"),
    ("Linux arm64", "aarch64-unknown-linux-musl"),
    ("Darwin x86_64", "x86_64-apple-darwin"),
    ("Darwin arm64", "aarch64-apple-darwin"),
];
const LINUX: &str = "Linux x86_64";
const LINUX_TARGET: &str = "x86_64-unknown-linux-musl";

/// Stands in for the binary: shows the process, its arguments and its input, and ends with 7.
const STAND_IN: &str = r#"#!/bin/sh
echo "pid=$$ path=$0"
for argument in "$@"; do printf '<%s>\n' "$argument"; done
/bin/cat
echo diagnostic >&2
exit 7
"#;

/// Writes through a child process: a file this process still holds open for writing can make
/// the execution of it fail with "text file busy" when tests run in parallel.
fn write_file(path: &Path, content: &[u8], mode: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat >"$1" && chmod "$2" "$1""#, "sh"])
        .arg(path)
        .arg(mode)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer.stdin.take().unwrap().write_all(content).unwrap();
    assert!(writer.wait().unwrap().success());
}

/// The shells the launcher is tried with; `sh` is what Claude Code calls.
fn shells() -> Vec<&'static str> {
    ["/bin/sh", "/bin/bash", "/bin/dash"]
        .into_iter()
        .filter(|shell| Path::new(shell).exists())
        .collect()
}

/// A package and, beside it, the only programs the launcher can find: recording `uname` and
/// `chmod`. The folder names hold spaces.
struct Package {
    root: TempDir,
}

impl Package {
    fn new() -> Self {
        let package = Self {
            root: tempfile::Builder::new()
                .prefix("launcher test ")
                .tempdir()
                .unwrap(),
        };
        write_file(&package.launcher(), SOURCE.as_bytes(), "644");
        let uname = r#"#!/bin/sh
echo "uname $*" >>"$CALLS"
case $1 in
-sm) echo "$SYSTEM" ;;
-r) echo "$RELEASE" ;;
esac
"#;
        let chmod = "#!/bin/sh\necho \"chmod $*\" >>\"$CALLS\"\nexec /bin/chmod \"$@\"\n";
        write_file(&package.tool("uname"), uname.as_bytes(), "755");
        write_file(&package.tool("chmod"), chmod.as_bytes(), "755");
        package
    }

    fn launcher(&self) -> PathBuf {
        self.root.path().join("native folder/argani")
    }

    fn tool(&self, name: &str) -> PathBuf {
        self.root.path().join("stand in tools").join(name)
    }

    fn binary(&self, target: &str) -> PathBuf {
        self.root
            .path()
            .join("native folder")
            .join(target)
            .join("argani")
    }

    fn install(&self, target: &str, mode: &str) {
        write_file(&self.binary(target), STAND_IN.as_bytes(), mode);
    }

    fn command(&self, shell: &str, system: &str, release: &str, arguments: &[&str]) -> Command {
        let mut command = Command::new(shell);
        command
            .arg(self.launcher())
            .args(arguments)
            .env("PATH", self.tool(""))
            .env("CALLS", self.root.path().join("calls"))
            .env("SYSTEM", system)
            .env("RELEASE", release)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }

    fn run(&self, shell: &str, system: &str, release: &str, arguments: &[&str]) -> Output {
        let child = self.command(shell, system, release, arguments).spawn();
        child.unwrap().wait_with_output().unwrap()
    }

    /// The programs the launcher called since the last look.
    fn take_calls(&self) -> Vec<String> {
        let calls = self.root.path().join("calls");
        let text = fs::read_to_string(&calls).unwrap_or_default();
        let _ = fs::remove_file(calls);
        text.lines().map(str::to_owned).collect()
    }

    /// Every entry below the package with its mode and content.
    fn snapshot(&self) -> Vec<(PathBuf, u32, Vec<u8>)> {
        let mut entries = Vec::new();
        let mut folders = vec![self.root.path().to_path_buf()];
        while let Some(folder) = folders.pop() {
            for found in fs::read_dir(folder).unwrap() {
                let path = found.unwrap().path();
                // The record of the stand-in tools is not part of the package.
                if path.ends_with("calls") {
                    continue;
                }
                let mode = fs::metadata(&path).unwrap().permissions().mode();
                if path.is_dir() {
                    folders.push(path.clone());
                }
                let content = fs::read(&path).unwrap_or_default();
                entries.push((path, mode, content));
            }
        }
        entries.sort();
        entries
    }
}

fn texts(language: Language, key: Key) -> (&'static str, &'static str) {
    match &entry(language, key).unwrap().body {
        Body::CauseAction { cause, action } => (cause, action),
        other => panic!("{} is not an error entry: {other:?}", key.name()),
    }
}

fn label(language: Language, key: Key) -> &'static str {
    match &entry(language, key).unwrap().body {
        Body::Text { text } => text,
        other => panic!("{} is not a label: {other:?}", key.name()),
    }
}

/// The message of `key` as the launcher must write it: Indonesian, then English.
fn message(key: Key, values: &[(&str, &str)]) -> String {
    [Language::Id, Language::En]
        .map(|language| {
            let (cause, action) = texts(language, key);
            format!(
                "{}: {}\n{} {}\n",
                label(language, key::STATE_ERROR),
                fill(cause, values).unwrap(),
                label(language, key::NEXT_STEP_LABEL),
                fill(action, values).unwrap(),
            )
        })
        .concat()
}

fn assert_failure(output: &Output, expected: &str) {
    assert_eq!(String::from_utf8_lossy(&output.stderr), expected);
    assert_eq!(output.status.code(), Some(3));
    assert!(output.stdout.is_empty());
}

fn assert_ran(output: &Output) {
    assert_eq!(output.status.code(), Some(7), "{output:?}");
}

// req: FR-DST-003 AC 1
#[test]
fn every_supported_platform_runs_its_own_binary() {
    for (system, target) in TARGETS {
        let package = Package::new();
        package.install(target, "755");
        let output = package.run("/bin/sh", system, "24.1.0", &["--version"]);
        assert_ran(&output);
        let stdout = String::from_utf8_lossy(&output.stdout);
        let path = package.binary(target);
        assert!(
            stdout.contains(&format!("path={}\n", path.display())),
            "{system}: {stdout}"
        );
    }
}

// req: FR-DST-003 AC 1
#[test]
fn the_built_binary_behaves_the_same_through_the_launcher() {
    let system = Command::new("uname").arg("-sm").output().unwrap();
    let system = String::from_utf8(system.stdout).unwrap();
    let target = TARGETS
        .iter()
        .find(|(name, _)| *name == system.trim())
        .unwrap()
        .1;
    let package = Package::new();
    let built = fs::read(env!("CARGO_BIN_EXE_argani")).unwrap();
    write_file(&package.binary(target), &built, "755");
    for arguments in [&["--version"][..], &["--help"], &["no-such-command"]] {
        let direct = Command::new(package.binary(target))
            .args(arguments)
            .output()
            .unwrap();
        let launched = Command::new("/bin/sh")
            .arg(package.launcher())
            .args(arguments)
            .output()
            .unwrap();
        assert_eq!(launched, direct, "{arguments:?}");
    }
}

// req: FR-DST-003 AC 6
#[test]
fn arguments_input_output_and_exit_code_pass_through_in_the_same_process() {
    let package = Package::new();
    package.install(LINUX_TARGET, "755");
    let arguments = [
        "hook",
        "before write",
        "",
        "*",
        "$HOME",
        "a'b\"c",
        "-x",
        "line\nbreak",
    ];
    let input = "{\"tool\": \"Write\",\n \"text\": \"no newline at the end\"}";
    for shell in shells() {
        let mut child = package
            .command(shell, LINUX, "", &arguments)
            .spawn()
            .unwrap();
        child
            .stdin
            .take()
            .unwrap()
            .write_all(input.as_bytes())
            .unwrap();
        let process = child.id();
        let output = child.wait_with_output().unwrap();

        let echoed: String = arguments.iter().map(|one| format!("<{one}>\n")).collect();
        let expected = format!(
            "pid={process} path={}\n{echoed}{input}",
            package.binary(LINUX_TARGET).display()
        );
        assert_eq!(String::from_utf8_lossy(&output.stdout), expected, "{shell}");
        assert_eq!(String::from_utf8_lossy(&output.stderr), "diagnostic\n");
        assert_eq!(output.status.code(), Some(7));
    }
}

#[test]
fn only_uname_and_a_needed_chmod_are_run() {
    let package = Package::new();
    for (_, target) in TARGETS {
        package.install(target, "755");
    }
    assert_ran(&package.run("/bin/sh", LINUX, "", &[]));
    assert_eq!(package.take_calls(), ["uname -sm"]);
    assert_ran(&package.run("/bin/sh", "Darwin arm64", "24.1.0", &[]));
    assert_eq!(package.take_calls(), ["uname -sm", "uname -r"]);
}

// req: FR-DST-003 AC 5
#[test]
fn a_binary_without_the_executable_bit_gets_it_for_the_owner_and_runs() {
    let package = Package::new();
    package.install(LINUX_TARGET, "644");
    let binary = package.binary(LINUX_TARGET);
    assert_ran(&package.run("/bin/sh", LINUX, "", &[]));
    let mode = fs::metadata(&binary).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o744);
    assert_eq!(
        package.take_calls(),
        [
            "uname -sm".to_owned(),
            format!("chmod u+x {}", binary.display())
        ]
    );
}

// req: FR-DST-003 AC 2
#[test]
fn an_unsupported_platform_is_reported_in_both_languages() {
    let package = Package::new();
    package.install(LINUX_TARGET, "755");
    let before = package.snapshot();
    for system in ["FreeBSD amd64", "Linux riscv64", ""] {
        let expected = message(
            key::PLATFORM_UNSUPPORTED,
            &[("platform", system), ("supported", SUPPORTED)],
        );
        for shell in shells() {
            assert_failure(&package.run(shell, system, "", &["board"]), &expected);
        }
    }
    assert_eq!(package.snapshot(), before);
}

// req: FR-DST-003 AC 7
#[test]
fn macos_before_11_is_refused_and_11_or_an_unreadable_release_runs() {
    let package = Package::new();
    package.install("x86_64-apple-darwin", "755");
    for shell in shells() {
        let output = package.run(shell, "Darwin x86_64", "19.6.0", &["board"]);
        let expected = message(key::MACOS_VERSION_UNSUPPORTED, &[("found", "19.6.0")]);
        assert_failure(&output, &expected);
        for release in ["20.1.0", "100.0.0", "", "unknown", "19beta.1"] {
            assert_ran(&package.run(shell, "Darwin x86_64", release, &[]));
        }
    }
}

// req: FR-DST-003 AC 8
#[test]
fn a_binary_that_is_missing_or_stays_unrunnable_means_an_incomplete_package() {
    let missing = Package::new();
    let folder_instead = Package::new();
    fs::create_dir_all(folder_instead.binary(LINUX_TARGET)).unwrap();
    let locked = Package::new();
    locked.install(LINUX_TARGET, "644");
    // A read-only plugin cache: `chmod` fails.
    write_file(&locked.tool("chmod"), b"#!/bin/sh\nexit 1\n", "755");

    for package in [&missing, &folder_instead, &locked] {
        let path = package.binary(LINUX_TARGET).display().to_string();
        let expected = message(key::PACKAGE_INCOMPLETE, &[("path", &path)]);
        let before = package.snapshot();
        for shell in shells() {
            assert_failure(&package.run(shell, LINUX, "", &["board"]), &expected);
        }
        assert_eq!(package.snapshot(), before);
    }
}

// req: FR-DST-003 AC 3
#[test]
fn a_launcher_failure_in_a_hook_is_silent_and_does_not_block() {
    let package = Package::new();
    for (system, release) in [
        ("FreeBSD amd64", ""),
        ("Darwin arm64", "19.6.0"),
        (LINUX, ""),
    ] {
        for shell in shells() {
            let output = package.run(shell, system, release, &["hook", "before-write"]);
            assert_eq!(output.status.code(), Some(0), "{system}");
            assert!(output.stdout.is_empty(), "{system}");
            assert!(output.stderr.is_empty(), "{system}");
        }
    }
}

// req: FR-DST-003 AC 4, FR-ARC-011
#[test]
fn the_texts_in_the_launcher_are_the_catalog_texts() {
    for language in [Language::Id, Language::En] {
        for key in [
            key::PLATFORM_UNSUPPORTED,
            key::MACOS_VERSION_UNSUPPORTED,
            key::PACKAGE_INCOMPLETE,
        ] {
            let (cause, action) = texts(language, key);
            for text in [cause, action] {
                assert!(SOURCE.contains(&format!("'{text}'")), "missing: {text}");
            }
        }
        for label in [
            format!("'{}: '", label(language, key::STATE_ERROR)),
            format!("'{} '", label(language, key::NEXT_STEP_LABEL)),
        ] {
            assert!(SOURCE.contains(&label), "missing: {label}");
        }
    }
    // Only these placeholders may stay in the file; `${name}` is shell syntax, not a placeholder.
    for (start, _) in SOURCE.match_indices('{') {
        let name: String = SOURCE[start + 1..]
            .chars()
            .take_while(char::is_ascii_lowercase)
            .collect();
        let closed = SOURCE[start + 1 + name.len()..].starts_with('}');
        if !name.is_empty() && closed && !SOURCE[..start].ends_with('$') {
            assert!(
                ["platform", "supported", "path", "found"].contains(&name.as_str()),
                "unfilled placeholder: {name}"
            );
        }
    }
}
