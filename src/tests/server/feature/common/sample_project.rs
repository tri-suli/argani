//! Temporary copies of the sample projects (FR-QAS-004).

use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::directory::{self, Snapshot};
use super::process::{TestHome, inherited_path, run};

pub const CODE_WITH_TESTS: &str = "code-with-tests";
pub const DOCUMENTATION: &str = "documentation-without-version-control";
pub const TWO_DIRECTORIES: &str = "code-with-two-directories";
pub const PROJECT_PROTOCOL: &str = "code-with-project-protocol";

pub fn original(name: &str) -> PathBuf {
    super::repository().join("sample-projects").join(name)
}

/// A copy of a sample project. Dropping it checks that the original is still unchanged.
pub struct SampleProject {
    root: TempDir,
    original: PathBuf,
    before: Snapshot,
}

impl SampleProject {
    pub fn copy(name: &str) -> Self {
        Self::of(original(name))
    }

    pub fn of(original: PathBuf) -> Self {
        let before = directory::snapshot(&original);
        let project = Self {
            root: tempfile::tempdir().unwrap(),
            original,
            before,
        };
        directory::copy(&project.original, &project.path());
        project
    }

    pub fn path(&self) -> PathBuf {
        self.root.path().join("project")
    }

    /// A path beside the project, removed with it.
    pub fn beside(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }
}

impl Drop for SampleProject {
    fn drop(&mut self) {
        if !std::thread::panicking() {
            let now = directory::snapshot(&self.original);
            assert_eq!(
                directory::changes(&self.before, &now),
                [],
                "a test changed {}",
                self.original.display()
            );
        }
    }
}

/// Runs `git` in `folder`, without the configuration of the developer.
pub fn git(folder: &Path, arguments: &[&str]) -> String {
    let home = TestHome::new();
    let mut command = home.command("git", &inherited_path());
    command
        .current_dir(folder)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .args(["-c", "user.name=Test", "-c", "user.email=test@example.com"])
        .args(arguments);
    let (_, output) = run(&mut command, b"").unwrap();
    assert!(output.status.success(), "git {arguments:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Turns a copied folder into a repository with one commit.
pub fn create_repository(folder: &Path) {
    assert!(!fs::exists(folder.join(".git")).unwrap());
    git(folder, &["init", "--quiet", "--initial-branch=main"]);
    git(folder, &["add", "--all"]);
    git(folder, &["commit", "--quiet", "--message=Initial commit"]);
}
