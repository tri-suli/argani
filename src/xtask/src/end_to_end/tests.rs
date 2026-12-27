use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

use tempfile::TempDir;

use super::*;
use crate::check::tests::{METADATA, Recorder, frontend, metadata, output};
use crate::check::{EXIT_FAILED, EXIT_PASSED};

/// A frontend whose target directory is `folder`, with the given release binaries in it.
fn prepared(folder: &str, binaries: &[&str]) -> (TempDir, Recorder, PathBuf) {
    let root = frontend();
    let target = root.path().join(folder);
    for binary in binaries {
        let path = target.join(binary);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, "").unwrap();
    }
    let mut tools = Recorder::complete(root.path());
    tools
        .outputs
        .insert(METADATA.into(), metadata(&target, "1.0.0-dev"));
    (root, tools, target)
}

const LOCAL: &str = "release/argani";
const DISTRIBUTION: &str = "release-distribution/release/argani";

// req: FR-STR-008 AC 11
#[test]
fn fails_without_the_release_binary() {
    let (root, mut tools, _) = prepared("src/target", &[DISTRIBUTION]);

    let (code, text) = output(root.path(), Some("end-to-end-tests"), &mut tools);

    assert_eq!(code, EXIT_FAILED);
    assert!(
        text.contains("\ncheck: release binary 'src/target/release/argani' not found; run 'cargo xtask build' first\nend-to-end-tests: failed in "),
        "{text}"
    );
    assert!(
        text.ends_with("check failed at stage 'end-to-end-tests'\n"),
        "{text}"
    );
    assert_eq!(tools.commands, ["npm ci"]);
}

// req: FR-STR-008 AC 14
#[test]
fn fails_without_the_distribution_binary() {
    let (root, mut tools, _) = prepared("src/target", &[LOCAL]);

    let (code, text) = output(root.path(), Some("end-to-end-tests"), &mut tools);

    assert_eq!(code, EXIT_FAILED);
    assert!(
        text.contains("\ncheck: distribution release binary 'src/target/release-distribution/release/argani' not found; run 'cargo xtask release-build' first\nend-to-end-tests: failed in "),
        "{text}"
    );
    assert!(
        text.ends_with("check failed at stage 'end-to-end-tests'\n"),
        "{text}"
    );
}

// req: FR-STR-008 AC 7, FR-STR-008 AC 10, FR-STR-008 AC 12, FR-STR-008 AC 14
#[test]
fn runs_both_test_suites_on_the_binaries_in_the_target_directory() {
    // Another target directory than the default, as `CARGO_TARGET_DIR` gives.
    let (root, mut tools, target) = prepared("elsewhere", &[LOCAL, DISTRIBUTION]);

    let (code, text) = output(root.path(), Some("end-to-end-tests"), &mut tools);

    assert_eq!(code, EXIT_PASSED, "{text}");
    assert!(
        text.contains("release binary 'elsewhere/release/argani', modified "),
        "{text}"
    );
    assert!(
        text.contains(
            "distribution release binary 'elsewhere/release-distribution/release/argani', modified "
        ),
        "{text}"
    );
    assert_eq!(
        tools.commands[1..],
        [
            "cargo test --package argani --test end_to_end --locked",
            "npx --no-install playwright test",
        ]
    );
    let variables = [
        format!("ARGANI_TEST_BINARY={}", target.join(LOCAL).display()),
        format!(
            "ARGANI_TEST_RELEASE_BINARY={}",
            target.join(DISTRIBUTION).display()
        ),
    ];
    assert_eq!(tools.variables, [variables.clone(), variables].concat());
}

#[test]
fn shows_a_time_as_a_utc_date() {
    for (seconds, shown) in [
        (0, "1970-01-01 00:00:00 UTC"),
        (951_782_400, "2000-02-29 00:00:00 UTC"),
        (1_798_761_599, "2026-12-31 23:59:59 UTC"),
    ] {
        assert_eq!(timestamp(UNIX_EPOCH + Duration::from_secs(seconds)), shown);
    }
}
