//! End-to-end tests of the release binary that `cargo xtask check` has built.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// The binary that `variable` names.
fn binary(variable: &str) -> PathBuf {
    let path = std::env::var_os(variable);
    assert!(
        path.is_some(),
        "{variable} is not set; run 'cargo xtask check --stage end-to-end-tests'"
    );
    PathBuf::from(path.unwrap_or_default())
}

/// A user folder without an Argani home, removed after the test. This target uses no crate, because
/// the tests of `xtask` build it in a workspace of its own.
struct UserFolder(PathBuf);

impl UserFolder {
    fn new(name: &str) -> Self {
        let name = format!("{name}-{}", std::process::id());
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(name);
        fs::create_dir_all(&folder).unwrap();
        Self(folder)
    }

    fn write(&self, path: &str, content: &str) {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    /// Calls the distribution binary, the one that a release ships.
    fn call(&self, arguments: &[&str]) -> Output {
        Command::new(binary("ARGANI_TEST_RELEASE_BINARY"))
            .args(arguments)
            .env_clear()
            .env("HOME", &self.0)
            .current_dir(&self.0)
            .output()
            .unwrap()
    }
}

impl Drop for UserFolder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn shown(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn reports_the_product_version() {
    let output = Command::new(binary("ARGANI_TEST_BINARY"))
        .arg("--version")
        .output()
        .unwrap();

    assert!(output.status.success(), "{output:?}");
    let text = String::from_utf8_lossy(&output.stdout);
    // The stage builds for this machine, statically against musl on Linux.
    let system = if cfg!(target_os = "macos") {
        "apple-darwin"
    } else {
        "unknown-linux-musl"
    };
    let expected = format!(
        "argani {} {}-{system}\n",
        env!("CARGO_PKG_VERSION"),
        std::env::consts::ARCH
    );
    assert_eq!(text, expected);
}

// req: FR-ARC-001 AC 3
#[test]
fn has_no_group_for_packages() {
    let user = UserFolder::new("package-group");

    let help = user.call(&["help"]);
    assert!(help.status.success(), "{help:?}");
    let help = shown(&help);
    assert!(help.contains("factory"), "{help}");
    assert!(!help.contains("package"), "{help}");

    let package = user.call(&["package", "--help"]);
    assert_eq!(package.status.code(), Some(2), "{package:?}");
    assert!(shown(&package).contains("\"key\":\"usage\""), "{package:?}");
}

// req: FR-ARC-015 AC 7
#[test]
fn creates_nothing_to_show_help_or_the_version() {
    let user = UserFolder::new("help-only");

    for arguments in [&["help"][..], &["factory", "--help"], &["--version"]] {
        let output = user.call(arguments);
        assert!(output.status.success(), "{arguments:?}: {output:?}");
    }

    assert_eq!(fs::read_dir(&user.0).unwrap().count(), 0);
}

// req: FR-ARC-011 AC 2, FR-TEC-008 AC 2
#[test]
fn has_the_texts_of_the_catalog_in_itself() {
    let user = UserFolder::new("catalog");
    let task = ".argani/projects/web/tasks/12-contact";
    user.write(".argani/home.json", "{\"schemaVersion\":1}");
    user.write(&format!("{task}/request.md"), "Add a contact page\n");
    user.write(&format!("{task}/intent.md"), "Status: agreed\n");

    for (language, expected) in [("indonesian", "ditolak"), ("english", "rejected")] {
        let project = format!(
            "{{\"schemaVersion\":1,\"name\":\"web\",\"prefix\":\"WEB\",\"paths\":[\"{}\"],\"language\":\"{language}\",\"verifyCommand\":\"none\"}}",
            user.0.display()
        );
        user.write(".argani/projects/web/project.json", &project);

        let output = user.call(&["check", "WEB-12", "intent.md"]);

        assert_eq!(output.status.code(), Some(1), "{output:?}");
        let text = shown(&output);
        assert!(text.contains("artifact-invalid"), "{text}");
        assert!(text.contains(expected), "{text}");
    }

    // It cannot read a source file that it does not name, wherever the sources are.
    let content = fs::read(binary("ARGANI_TEST_RELEASE_BINARY")).unwrap();
    let source = b"resources/messages";
    assert!(!content.windows(source.len()).any(|part| part == source));
}
