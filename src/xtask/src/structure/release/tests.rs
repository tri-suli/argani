use super::super::test_repository::{MANIFEST, TestRepository};

const WITHOUT_ENTRY: &str = "without a CHANGELOG entry";

fn released(version: &str) -> TestRepository {
    let repository = TestRepository::new();
    repository.write("src/Cargo.toml", &MANIFEST.replace("1.0.0-dev", "1.0.0"));
    repository.git(&["commit", "--quiet", "--message", "release"]);
    repository.git(&["tag", "--annotate", "--message", "release", "v1.0.0"]);
    repository.write("src/Cargo.toml", &MANIFEST.replace("1.0.0-dev", version));
    repository
}

// req: FR-REL-006
#[test]
fn accepts_only_the_first_version_before_the_first_release() {
    let repository = TestRepository::new();
    repository.omits("has version");
    repository.write("src/Cargo.toml", &MANIFEST.replace("1.0.0-dev", "1.0.1"));
    repository.reports("structure: 'src/Cargo.toml' has version '1.0.1', which is not valid before the tag 'v1.0.0'");
}

// req: FR-REL-006
#[test]
fn accepts_the_release_or_the_next_version_after_a_tag() {
    released("1.0.0").omits("has version");
    released("1.1.0-dev").omits("has version");
    released("1.0.0-dev").reports("which is not valid after the tag 'v1.0.0'");
    released("1.2.0").reports("which is not valid after the tag 'v1.0.0'");
}

// req: FR-REL-006
#[test]
fn ignores_tags_of_another_history() {
    let repository = TestRepository::new();
    repository.git(&["commit", "--quiet", "--message", "start"]);
    repository.git(&["checkout", "--quiet", "--orphan", "other"]);
    repository.git(&["commit", "--quiet", "--message", "other"]);
    repository.git(&["tag", "v2.7.0"]);
    repository.git(&["checkout", "--quiet", "develop"]);
    repository.omits("has version");
}

// req: FR-REL-011 AC 3, FR-REL-011 AC 6
#[test]
fn requires_an_entry_when_product_files_change_after_a_release() {
    for version in ["1.0.0", "1.1.0-dev"] {
        let repository = released(version);
        repository.write("src/app/app.rs", "pub fn run() {}\npub fn stop() {}\n");
        repository.reports("'src/app/app.rs' changed since 'v1.0.0' without a CHANGELOG entry");
        repository.write(
            "CHANGELOG.md",
            "## [Unreleased]\n\n### Added\n\n- A stop command.\n",
        );
        repository.omits(WITHOUT_ENTRY);
    }
}

// req: FR-REL-011 AC 4, FR-REL-011 AC 7
#[test]
fn needs_no_entry_for_the_marketplace_or_the_version_value() {
    let repository = released("1.1.0-dev");
    repository.write(
        ".claude-plugin/marketplace.json",
        "{\"owner\": {\"name\": \"tri-suli\"}}\n",
    );
    repository.omits(WITHOUT_ENTRY);
}

// req: FR-REL-011
#[test]
fn requires_the_unreleased_heading() {
    let repository = TestRepository::new();
    repository.write("CHANGELOG.md", "# Changelog\n");
    repository.reports("'CHANGELOG.md' has no '## [Unreleased]' section");
}

// req: FR-REL-006, FR-REL-011 AC 3
#[test]
fn ignores_the_git_settings_of_the_user() {
    let repository = released("1.1.0-dev");
    for (key, value) in [
        ("color.ui", "always"),
        ("color.diff", "always"),
        ("diff.external", "true"),
        ("column.ui", "always"),
    ] {
        repository.git(&["config", key, value]);
    }
    repository.omits("has version");
    repository.omits(WITHOUT_ENTRY);
    let changed = MANIFEST
        .replace("1.0.0-dev", "1.1.0-dev")
        .replace("strip = true", "strip = false");
    repository.write("src/Cargo.toml", &changed);
    repository.reports("'src/Cargo.toml' changed since 'v1.0.0' without a CHANGELOG entry");
}

// req: FR-REL-011
#[test]
fn reports_a_git_command_that_fails() {
    let repository = released("1.1.0-dev");
    let blob = std::process::Command::new("git")
        .args(["rev-parse", "v1.0.0:src/Cargo.toml"])
        .current_dir(repository.path())
        .output()
        .unwrap();
    let id = String::from_utf8(blob.stdout).unwrap();
    let (folder, file) = id.trim().split_at(2);
    std::fs::remove_file(
        repository
            .path()
            .join(".git/objects")
            .join(folder)
            .join(file),
    )
    .unwrap();
    repository.reports("structure: cannot compare with 'v1.0.0' because git failed");
}

// req: FR-REL-006
#[test]
fn reports_a_shallow_clone() {
    let repository = released("1.1.0-dev");
    repository.git(&["commit", "--quiet", "--message", "next"]);
    let head = std::process::Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(repository.path())
        .output()
        .unwrap();
    std::fs::write(repository.path().join(".git/shallow"), head.stdout).unwrap();
    repository.reports("structure: the clone is shallow, so release tags cannot be read; fetch the full history, for example with 'fetch-depth: 0' on actions/checkout");
    repository.omits("has version");
}

// req: FR-REL-006
#[test]
fn prefers_the_version_of_the_package_table() {
    let repository = TestRepository::new();
    repository.write(
        "src/Cargo.toml",
        &MANIFEST.replace("version.workspace = true", "version = \"3.0.0\""),
    );
    repository.reports("has version '3.0.0'");
}
