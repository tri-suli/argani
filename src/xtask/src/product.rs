//! `cargo xtask build`, `cargo xtask release-build`, and the `build` stage.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::check::{EXIT_FAILED, EXIT_PASSED};
use crate::process::Toolbox;

/// Cargo feature that marks a distribution binary.
const DISTRIBUTION_FEATURE: &str = "release-distribution";
/// Folder below the target directory, so that the two release binaries do not overwrite each other.
const DISTRIBUTION_FOLDER: &str = "release-distribution";
/// Common start of the variable names of the test interface, which only debug builds may carry.
const TEST_INTERFACE: &[u8] = b"ARGANI_TEST_";
/// The oldest macOS that the release binaries support.
const MACOS_MINIMUM: &str = "11.0";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// The binary of `cargo xtask build`, also copied into the plugin.
    Local,
    /// The binary with the distribution marker, of `cargo xtask release-build`.
    Distribution,
}

/// The facts about the workspace that Cargo reports.
pub struct Workspace {
    pub target_directory: PathBuf,
    /// Source version of the product.
    pub version: String,
}

impl Workspace {
    pub fn read(source: &Path, tools: &mut dyn Toolbox) -> Option<Self> {
        let command = ["cargo", "metadata", "--format-version", "1", "--no-deps"];
        let metadata: Value = serde_json::from_str(&tools.capture(source, &command)?).ok()?;
        let product = metadata["packages"]
            .as_array()?
            .iter()
            .find(|package| package["name"] == "argani")?;
        Some(Self {
            target_directory: PathBuf::from(metadata["target_directory"].as_str()?),
            version: product["version"].as_str()?.to_owned(),
        })
    }

    /// Where the release binary of `kind` is left, on every platform.
    pub fn binary(&self, kind: Kind) -> PathBuf {
        self.folder(kind).join("release").join("argani")
    }

    fn folder(&self, kind: Kind) -> PathBuf {
        match kind {
            Kind::Local => self.target_directory.clone(),
            Kind::Distribution => self.target_directory.join(DISTRIBUTION_FOLDER),
        }
    }
}

/// The release target of this machine; Linux binaries are linked statically against musl.
pub fn local_target() -> Option<&'static str> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Some("x86_64-unknown-linux-musl"),
        ("linux", "aarch64") => Some("aarch64-unknown-linux-musl"),
        ("macos", "x86_64") => Some("x86_64-apple-darwin"),
        ("macos", "aarch64") => Some("aarch64-apple-darwin"),
        _ => None,
    }
}

/// `path` as shown to a person: relative to the repository root when it is inside it.
pub fn shown(root: &Path, path: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .display()
        .to_string()
}

pub fn command(root: &Path, kind: Kind, tools: &mut dyn Toolbox) -> u8 {
    let mut say = |line: String| println!("{line}");
    if !tools.run(&root.join("src"), &["npm", "ci"]) {
        say("build: 'npm ci' failed; fix the error it prints".into());
        return EXIT_FAILED;
    }
    match build(root, kind, tools, &mut say) {
        Ok(binary) => {
            say(shown(root, &binary));
            EXIT_PASSED
        }
        Err(message) => {
            say(message);
            EXIT_FAILED
        }
    }
}

/// Builds the frontend and then the release binary; the npm packages are already installed.
fn build(
    root: &Path,
    kind: Kind,
    tools: &mut dyn Toolbox,
    say: &mut impl FnMut(String),
) -> Result<PathBuf, String> {
    let source = root.join("src");
    let target = local_target().ok_or("build: this platform is not a release target")?;
    let workspace = Workspace::read(&source, tools)
        .ok_or("build: 'cargo metadata' failed; run it in src/ and fix the error it prints")?;
    if !tools.run(&source, &["npx", "--no-install", "vite", "build"]) {
        return Err("build: the frontend build failed; fix the error it prints".into());
    }
    let folder = workspace.folder(kind);
    let folder_text = folder.display().to_string();
    let mut cargo = vec!["cargo", "build", "--release", "--locked"];
    cargo.extend(["--package", "argani", "--target", target]);
    cargo.extend(["--target-dir", &folder_text]);
    if kind == Kind::Distribution {
        cargo.extend(["--features", DISTRIBUTION_FEATURE]);
    }
    let deployment = [("MACOSX_DEPLOYMENT_TARGET", MACOS_MINIMUM.as_ref())];
    let variables: &[_] = if target.ends_with("-apple-darwin") {
        &deployment
    } else {
        &[]
    };
    if !tools.run_with(&source, &cargo, variables) {
        return Err("build: the release build failed; fix the error it prints".into());
    }
    let binary = workspace.binary(kind);
    let built = folder.join(target).join("release").join("argani");
    copy(&built, &binary)?;
    if kind == Kind::Local {
        let native = root.join("plugins/argani/native");
        copy(&source.join("launcher/argani.sh"), &native.join("argani"))?;
        copy(&binary, &native.join(target).join("argani"))?;
        say(format!(
            "build: copied the launcher and the binary to {}",
            shown(root, &native)
        ));
    }
    Ok(binary)
}

pub(crate) fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let copied = || -> std::io::Result<()> {
        if let Some(folder) = to.parent() {
            std::fs::create_dir_all(folder)?;
        }
        // Writing into a binary that is running fails, replacing it does not.
        match std::fs::remove_file(to) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        std::fs::copy(from, to).map(drop)
    };
    copied().map_err(|error| {
        format!(
            "build: cannot copy '{}' to '{}': {error}",
            from.display(),
            to.display()
        )
    })
}

/// The `build` stage: both release builds, then the checks on the binaries.
pub fn check(root: &Path, tools: &mut dyn Toolbox, say: &mut impl FnMut(String)) -> bool {
    let mut passed = true;
    for kind in [Kind::Local, Kind::Distribution] {
        match build(root, kind, tools, say) {
            Ok(binary) => {
                say(shown(root, &binary));
                passed &= inspect(root, &binary, tools, say);
            }
            Err(message) => {
                say(message);
                return false;
            }
        }
    }
    passed
}

/// Linux binaries need no library at all, macOS binaries only those of the system and run on macOS
/// 11.0 (PRD-10 FR-TEC-003).
fn links(
    source: &Path,
    program: &str,
    target: &str,
    name: &str,
    tools: &mut dyn Toolbox,
    say: &mut impl FnMut(String),
) -> bool {
    let apple = target.ends_with("-apple-darwin");
    let (tool, flags) = if apple {
        ("otool", ["-L", "-l"])
    } else {
        ("readelf", ["-d", "-l"])
    };
    let mut reports = Vec::new();
    for flag in flags {
        let Some(report) = tools.capture(source, &[tool, flag, program]) else {
            say(format!(
                "build: '{tool} {flag}' failed on '{name}'; install '{tool}' and run it to see why"
            ));
            return false;
        };
        reports.push(report);
    }
    let problems = if apple {
        macos_problems(&reports[0], &reports[1])
    } else {
        linux_problems(&reports[0], &reports[1])
    };
    let passed = problems.is_empty();
    for problem in problems {
        say(format!(
            "build: '{name}' {problem}; remove the dependency or the build setting that causes it"
        ));
    }
    passed
}

fn linux_problems(dynamic_section: &str, program_headers: &str) -> Vec<String> {
    let mut problems = Vec::new();
    if dynamic_section.contains("(NEEDED)") {
        problems.push("needs a shared library (NEEDED)".into());
    }
    let interpreted = |line: &str| line.split_whitespace().next() == Some("INTERP");
    if program_headers.lines().any(interpreted) {
        problems.push("asks for a program interpreter (INTERP)".into());
    }
    problems
}

fn macos_problems(libraries: &str, load_commands: &str) -> Vec<String> {
    let mut problems: Vec<String> = libraries
        .lines()
        .filter(|line| line.starts_with('\t'))
        .map(|line| line.trim().split(" (").next().unwrap_or_default())
        .filter(|library| {
            !library.starts_with("/usr/lib/") && !library.starts_with("/System/Library/")
        })
        .map(|library| format!("links '{library}', which is not a system library"))
        .collect();
    // Newer linkers write `minos`, older ones a `version` in a load command of its own.
    let (mut old_command, mut minimum) = (false, None);
    for line in load_commands.lines() {
        let mut words = line.split_whitespace();
        match (words.next(), words.next()) {
            (Some("cmd"), command) => old_command = command == Some("LC_VERSION_MIN_MACOSX"),
            (Some("minos"), version) => minimum = version,
            (Some("version"), version) if old_command => minimum = version,
            _ => {}
        }
    }
    if minimum != Some(MACOS_MINIMUM) {
        problems.push(format!(
            "has the minimum macOS version '{}' instead of {MACOS_MINIMUM}",
            minimum.unwrap_or("none")
        ));
    }
    problems
}

fn inspect(
    root: &Path,
    binary: &Path,
    tools: &mut dyn Toolbox,
    say: &mut impl FnMut(String),
) -> bool {
    let source = root.join("src");
    let name = shown(root, binary);
    let Some(expected) = Workspace::read(&source, tools).map(|workspace| workspace.version) else {
        say("build: 'cargo metadata' failed; run it in src/ and fix the error it prints".into());
        return false;
    };
    let program = binary.display().to_string();
    let target = local_target().unwrap_or_default();
    let mut passed = links(&source, &program, target, &name, tools, say);
    let report = tools.capture(&source, &[&program, "--version"]);
    // The output is "argani <version> <target>".
    match report
        .as_deref()
        .and_then(|report| report.split_whitespace().nth(1))
    {
        Some(found) if found == expected => {}
        found => {
            say(format!(
                "build: '{name} --version' reports version '{}' but src/Cargo.toml has '{expected}'; rebuild the binary from this source",
                found.unwrap_or("none")
            ));
            passed = false;
        }
    }
    match std::fs::read(binary) {
        Ok(bytes)
            if bytes
                .windows(TEST_INTERFACE.len())
                .any(|w| w == TEST_INTERFACE) =>
        {
            say(format!(
                "build: '{name}' contains the test interface; compile it only into debug builds"
            ));
            passed = false;
        }
        Ok(_) => {}
        Err(error) => {
            say(format!("build: cannot read '{name}': {error}"));
            passed = false;
        }
    }
    passed
}

#[cfg(test)]
mod tests;
