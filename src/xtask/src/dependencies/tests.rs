use std::process::Command;

use serde_json::json;
use tempfile::TempDir;

use super::*;
use crate::check::tests::Recorder;
use crate::process::System;

fn write(root: &Path, files: &[(&str, &str)]) {
    for (path, content) in files {
        let file = root.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
}

fn package(name: &str, rest: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2024\"\npublish = false\n{rest}"
    )
}

/// Runs a command that has to start, and returns whether it passed and everything it printed.
fn real(directory: &Path, command: &[&str]) -> (bool, String) {
    let captured = System.output(directory, command).unwrap();
    (captured.code == Some(0), captured.stdout + &captured.stderr)
}

/// A workspace whose only member `app` depends on path crates outside of it, each with a license.
fn licensed(crates: &[(&str, &str)]) -> TempDir {
    let root = TempDir::new().unwrap();
    let dependencies: String = crates
        .iter()
        .map(|(name, _)| format!("{name} = {{ path = \"../{name}\" }}\n"))
        .collect();
    let app = package(
        "app",
        &format!("license = \"MIT\"\n[workspace]\n[dependencies]\n{dependencies}"),
    );
    write(
        root.path(),
        &[
            ("app/Cargo.toml", &app),
            ("app/src/lib.rs", ""),
            ("app/deny.toml", DENY),
        ],
    );
    for (name, license) in crates {
        let manifest = package(name, &format!("license = \"{license}\"\n"));
        write(
            root.path(),
            &[
                (&format!("{name}/Cargo.toml"), &manifest),
                (&format!("{name}/src/lib.rs"), ""),
            ],
        );
    }
    assert!(
        real(
            &root.path().join("app"),
            &["cargo", "generate-lockfile", "--offline"]
        )
        .0
    );
    root
}

fn deny_check(directory: &Path, check: &str) -> (bool, String) {
    let command = [
        "cargo",
        "deny",
        "--config",
        "deny.toml",
        "--offline",
        "check",
        check,
    ];
    real(directory, &command)
}

// The table of PRD-10 section 10.2, and `mimalloc` for the Linux musl binaries.
// req: FR-TEC-007 AC 1
#[test]
fn allows_the_product_no_other_crate_than_the_specified_ones() {
    let allowed: toml::Table = toml::from_str(ALLOWED).unwrap();

    let runtime = allowed_list(&allowed, "crates", "runtime");

    let specified = [
        "axum",
        "clap",
        "globset",
        "httparse",
        "ignore",
        "jiff",
        "mimalloc",
        "pulldown-cmark",
        "rusqlite",
        "rust-embed",
        "rustix",
        "serde",
        "serde_json",
        "sha2",
        "similar",
        "tokio",
        "unicode-normalization",
    ];
    assert_eq!(runtime, BTreeSet::from(specified));
}

// req: FR-TEC-005 AC 1, FR-TEC-007 AC 1
#[test]
fn reports_an_unlisted_dependency_of_the_workspace_and_of_the_fuzz_workspace() {
    let root = TempDir::new().unwrap();
    let product = package(
        "argani",
        "[workspace]\nexclude = [\"tests\"]\n[dependencies]\nfoo = { path = \"../foo\" }\n\
         toml = { path = \"../toml\" }\n",
    );
    let fuzz = package(
        "fuzz",
        "[workspace]\n[dependencies]\nfoo = { path = \"../../../../foo\" }\n",
    );
    write(
        root.path(),
        &[
            ("foo/Cargo.toml", &package("foo", "")),
            ("foo/src/lib.rs", ""),
            // Listed for development only.
            ("toml/Cargo.toml", &package("toml", "")),
            ("toml/src/lib.rs", ""),
            ("src/Cargo.toml", &product),
            ("src/src/lib.rs", ""),
            ("src/tests/server/fuzz/Cargo.toml", &fuzz),
            ("src/tests/server/fuzz/src/lib.rs", ""),
        ],
    );

    let source = root.path().join("src").canonicalize().unwrap();
    let violations = direct_crates(&source, true, &mut System);

    assert_eq!(violations.len(), 3, "{violations:?}");
    for (violation, (manifest, name)) in violations.iter().zip([
        ("src/Cargo.toml", "foo"),
        ("src/Cargo.toml", "toml"),
        ("src/tests/server/fuzz/Cargo.toml", "foo"),
    ]) {
        let start = format!("dependencies: '{manifest}' depends on '{name}'");
        assert!(violation.starts_with(&start), "{violation}");
    }
}

// req: FR-TEC-005 AC 3
#[test]
fn cargo_deny_rejects_a_git_dependency() {
    let root = TempDir::new().unwrap();
    let remote = root.path().join("remote");
    write(
        &remote,
        &[
            ("Cargo.toml", &package("foo", "license = \"MIT\"\n")),
            ("src/lib.rs", ""),
        ],
    );
    for arguments in [
        ["init", "--quiet"].as_slice(),
        &["add", "."],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "--quiet",
            "-m",
            "c",
        ],
    ] {
        let status = Command::new("git")
            .args(arguments)
            .current_dir(&remote)
            .status()
            .unwrap();
        assert!(status.success());
    }
    let app = package(
        "app",
        &format!(
            "license = \"MIT\"\n[workspace]\n[dependencies]\nfoo = {{ git = \"file://{}\" }}\n",
            remote.display()
        ),
    );
    write(
        root.path(),
        &[
            ("app/Cargo.toml", &app),
            ("app/src/lib.rs", ""),
            ("app/deny.toml", DENY),
        ],
    );
    // A Cargo home of its own keeps the checkout of the dependency out of the one of the developer.
    let home = root.path().join("home");
    let run = |arguments: &[&str]| {
        Command::new("cargo")
            .args(arguments)
            .current_dir(root.path().join("app"))
            .env("CARGO_HOME", &home)
            .output()
            .unwrap()
    };
    assert!(run(&["generate-lockfile"]).status.success());

    let result = run(&[
        "deny",
        "--config",
        "deny.toml",
        "--offline",
        "check",
        "sources",
    ]);

    let text = String::from_utf8_lossy(&result.stderr);
    assert!(!result.status.success(), "{text}");
    assert!(text.contains("source-not-allowed"), "{text}");
}

// req: FR-TEC-005 AC 4
#[test]
fn cargo_deny_allows_ncsa_only_for_the_fuzzer_library() {
    let fuzzer = licensed(&[("libfuzzer-sys", "NCSA")]);
    let (passed, text) = deny_check(&fuzzer.path().join("app"), "licenses");
    assert!(passed, "{text}");

    let other = licensed(&[("libfuzzer-sys", "NCSA"), ("other-crate", "NCSA")]);
    let (passed, text) = deny_check(&other.path().join("app"), "licenses");
    assert!(!passed, "{text}");
    assert!(text.contains("other-crate"), "{text}");
}

// req: FR-QAS-021 AC 2
#[test]
fn cargo_deny_rejects_a_license_outside_the_list() {
    let root = licensed(&[("copyleft", "GPL-3.0-only")]);
    let (passed, text) = deny_check(&root.path().join("app"), "licenses");
    assert!(!passed, "{text}");
    assert!(text.contains("copyleft"), "{text}");
}

// req: FR-TEC-015 AC 2, FR-QAS-021 AC 1
#[test]
fn cargo_deny_rejects_a_locked_crate_with_an_open_advisory() {
    rejected_advisory("");
}

#[test]
fn cargo_deny_rejects_unsound_and_unmaintained_crates_of_a_dependency() {
    for kind in ["unsound", "unmaintained"] {
        rejected_advisory(&format!("informational = \"{kind}\"\n"));
    }
}

/// `app` depends on `vulnerable` through `wrapper`; `extra` is added to the advisory.
fn rejected_advisory(extra: &str) {
    // The URL is never fetched; cargo-deny 0.22 keeps its copy in this folder below `db-path`.
    const URL: &str = "https://example.invalid/advisories";
    const FOLDER: &str = "dbs/advisories-edc4f0fc869d2904";
    let root = TempDir::new().unwrap();
    let app = package(
        "app",
        "license = \"MIT\"\n[workspace]\n[dependencies]\nwrapper = \"0.1\"\n",
    );
    let databases = root.path().join("dbs");
    let deny = DENY.replace(
        "[advisories]",
        &format!(
            "[advisories]\ndb-path = '{}'\ndb-urls = ['{URL}']",
            databases.display()
        ),
    );
    let checksum = format!("{{\"files\":{{}},\"package\":\"{}\"}}", "0".repeat(64));
    let advisory = format!(
        "```toml\n[advisory]\nid = \"RUSTSEC-2000-0001\"\npackage = \"vulnerable\"\ndate = \"2000-01-01\"\n{extra}[versions]\npatched = []\n```\n\n# A test advisory\n\nText.\n"
    );
    let wrapper = package(
        "wrapper",
        "license = \"MIT\"\n[dependencies]\nvulnerable = \"0.1\"\n",
    );
    let vulnerable = package("vulnerable", "license = \"MIT\"\n");
    write(
        root.path(),
        &[
            ("app/Cargo.toml", &app),
            ("app/src/lib.rs", ""),
            ("app/deny.toml", &deny),
            // The crate comes from a local folder but keeps the registry as its source.
            (
                "app/.cargo/config.toml",
                "[source.crates-io]\nreplace-with = \"local\"\n[source.local]\ndirectory = \"vendor\"\n",
            ),
            ("app/vendor/vulnerable/Cargo.toml", &vulnerable),
            ("app/vendor/vulnerable/src/lib.rs", ""),
            ("app/vendor/vulnerable/.cargo-checksum.json", &checksum),
            ("app/vendor/wrapper/Cargo.toml", &wrapper),
            ("app/vendor/wrapper/src/lib.rs", ""),
            ("app/vendor/wrapper/.cargo-checksum.json", &checksum),
            (
                &format!("{FOLDER}/crates/vulnerable/RUSTSEC-2000-0001.md"),
                &advisory,
            ),
        ],
    );
    let folder = root.path().join(FOLDER);
    for arguments in [
        ["init", "--quiet"].as_slice(),
        &["add", "."],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "--quiet",
            "-m",
            "c",
        ],
    ] {
        let status = Command::new("git")
            .args(arguments)
            .current_dir(&folder)
            .status()
            .unwrap();
        assert!(status.success());
    }
    let source = root.path().join("app");
    let (locked, text) = real(&source, &["cargo", "generate-lockfile", "--offline"]);
    assert!(locked, "{text}");

    let (passed, text) = deny_check(&source, "advisories");

    assert!(!passed, "{text}");
    assert!(text.contains("RUSTSEC-2000-0001"), "{text}");
    assert!(text.contains("vulnerable v0.1.0"), "{text}");
}

// req: FR-QAS-021 AC 2, FR-TEC-005
#[test]
fn reports_an_npm_package_with_another_license_or_source_or_without_a_listing() {
    let root = TempDir::new().unwrap();
    let registry = |license: &str| json!({"license": license, "resolved": format!("{REGISTRY}a.tgz"), "integrity": "sha512-a"});
    let lock = json!({"packages": {
        "": {},
        "node_modules/dual": registry("(MPL-2.0 OR GPL-3.0)"),
        // Shipped inside the tarball of another package, so it has no address of its own.
        "node_modules/dual/node_modules/bundled": {"license": "MIT", "inBundle": true},
        "node_modules/@fontsource/ibm-plex-mono": registry("OFL-1.1"),
        "node_modules/copyleft": registry("MIT AND GPL-3.0"),
        "node_modules/font": registry("OFL-1.1"),
        "node_modules/vite": {"license": "MIT", "resolved": "git+ssh://host/vite.git"},
        "node_modules/hidden": {"license": "MIT", "resolved": "git+ssh://host/a.git", "inBundle": true},
        "node_modules/unhashed": {"license": "MIT", "resolved": format!("{REGISTRY}a.tgz")},
        "node_modules/alias": {"name": "leftpad", "license": "MIT", "resolved": format!("{REGISTRY}a.tgz"), "integrity": "sha512-a"},
    }});
    let manifest = json!({"dependencies": {"vite": "1"}, "devDependencies": {"leftpad": "1"}});
    write(
        root.path(),
        &[
            ("package.json", &manifest.to_string()),
            ("package-lock.json", &lock.to_string()),
        ],
    );

    let violations = npm(root.path()).join("\n");

    for part in [
        "depends on 'vite'",
        "depends on 'leftpad'",
        "'copyleft' has the license 'MIT AND GPL-3.0'",
        "'font' has the license 'OFL-1.1'",
        "'vite' does not come from the npm registry",
        "'hidden' does not come from the npm registry",
        "'unhashed' does not come from the npm registry",
        "'alias' is really 'leftpad'",
    ] {
        assert!(violations.contains(part), "{part}: {violations}");
    }
    assert_eq!(violations.lines().count(), 8, "{violations}");
    // The old lockfile format lists its packages elsewhere.
    write(
        root.path(),
        &[("package-lock.json", "{\"dependencies\": {}}")],
    );
    assert!(npm(root.path())[0].contains("cannot be read"));
}

/// A package with its features and its dependencies with their kind.
type Package<'a> = (&'a str, &'a [&'a str], &'a [(&'a str, Option<&'a str>)]);

/// `cargo metadata` of a graph of these packages.
fn resolved(packages: &[Package]) -> Recorder {
    let listed: Vec<Value> = packages
        .iter()
        .map(|(name, ..)| json!({"id": name, "name": name}))
        .collect();
    let nodes: Vec<Value> = packages
        .iter()
        .map(|(name, features, dependencies)| {
            let dependencies: Vec<Value> = dependencies
                .iter()
                .map(|(to, kind)| json!({"pkg": to, "dep_kinds": [{"kind": kind}]}))
                .collect();
            json!({"id": name, "features": features, "deps": dependencies})
        })
        .collect();
    let mut tools = Recorder::default();
    tools.outputs.insert(
        "cargo metadata --format-version 1 --locked".into(),
        json!({"packages": listed, "resolve": {"nodes": nodes}}).to_string(),
    );
    tools
}

// req: FR-QAS-025 AC 2, FR-TEC-006 AC 3
#[test]
fn reports_denied_crates_and_features_of_the_binary_with_the_path_to_them() {
    let mut tools = resolved(&[
        ("argani", &[], &[("argani-core", None), ("hyper", None)]),
        (
            "argani-core",
            &[],
            &[("reqwest", None), ("ureq", None), ("git2", Some("build"))],
        ),
        ("hyper", &["server", "client"], &[]),
        ("reqwest", &[], &[]),
        ("git2", &[], &[]),
        ("ureq", &[], &[]),
    ]);

    let violations = graph(Path::new("."), &mut tools).join("\n");

    for part in [
        "the crate 'reqwest' (argani -> argani-core -> reqwest)",
        "the crate 'git2' (argani -> argani-core -> git2)",
        "the crate 'ureq' (argani -> argani-core -> ureq)",
        "the feature 'client' of 'hyper' (argani -> hyper)",
    ] {
        assert!(violations.contains(part), "{part}: {violations}");
    }
    assert_eq!(violations.lines().count(), 4, "{violations}");
}

// req: FR-TEC-004 AC 2
#[test]
fn keeps_the_async_server_out_of_the_library_crates() {
    let mut tools = resolved(&[
        ("argani", &[], &[("axum", None)]),
        (
            "argani-core",
            &[],
            &[("tokio", None), ("reqwest", Some("dev"))],
        ),
        ("axum", &[], &[]),
        ("tokio", &[], &[]),
        ("reqwest", &[], &[]),
    ]);

    let violations = graph(Path::new("."), &mut tools);

    assert_eq!(violations.len(), 1, "{violations:?}");
    assert!(
        violations[0].starts_with("dependencies: 'argani-core' must not depend on 'tokio'"),
        "{violations:?}"
    );
}

// req: FR-QAS-021
#[test]
fn accepts_an_advisory_exception_only_with_a_reason_and_at_most_90_days() {
    let today = day_number("2026-12-26").unwrap();
    let judged = |reason: &str, expiry: &str| {
        let deny = format!(
            "[advisories]\nignore = [{{ id = \"RUSTSEC-0000-0000\", reason = \"{reason}\", expiry = \"{expiry}\" }}]\n"
        );
        exceptions(&deny, today).is_empty()
    };
    assert!(judged("created 2026-12-01: no fix yet", "2027-03-01"));
    assert!(!judged("created 2026-12-01: no fix yet", "2027-03-02"));
    assert!(!judged("created 2026-12-01: no fix yet", "2026-12-25"));
    assert!(!judged("no fix yet", "2027-01-01"));
    assert!(!exceptions("[advisories]\nignore = [\"RUSTSEC-0000-0000\"]", today).is_empty());
    assert!(exceptions(DENY, today).is_empty());
    assert_eq!(day_number("1970-01-01"), Some(0));
    assert_eq!(day_number("2000-03-01"), Some(11_017));
}

// req: FR-TEC-005 AC 1, FR-QAS-025 AC 2
#[test]
fn metadata_without_the_product_is_a_violation() {
    for found in ["{}", r#"{"packages": [], "resolve": {"nodes": []}}"#] {
        let mut tools = Recorder::default();
        for command in [
            "cargo metadata --format-version 1 --no-deps --manifest-path Cargo.toml",
            "cargo metadata --format-version 1 --locked",
        ] {
            tools.outputs.insert(command.into(), found.into());
        }

        let listed = direct_crates(Path::new("."), false, &mut tools);
        let linked = graph(Path::new("."), &mut tools);

        assert_eq!((listed.len(), linked.len()), (1, 1), "{found}");
    }
}

// req: FR-QAS-021 AC 2, FR-QAS-025 AC 2, FR-TEC-005 AC 1
#[test]
fn the_stage_fails_on_each_kind_of_violation_of_its_own() {
    let outcome = |crates: &str, linked: &str, npm: &str, deny: &str| {
        let root = TempDir::new().unwrap();
        write(
            root.path(),
            &[
                ("src/package.json", npm),
                ("src/package-lock.json", "{\"packages\": {}}"),
            ],
        );
        let direct: Vec<Value> = crates
            .split_whitespace()
            .map(|name| json!({"name": name}))
            .collect();
        let mut tools = resolved(&[("argani", &[], &[(linked, None)]), (linked, &[], &[])]);
        tools.outputs.insert(
            "cargo metadata --format-version 1 --no-deps --manifest-path Cargo.toml".into(),
            json!({"packages": [{"name": "argani", "dependencies": direct}]}).to_string(),
        );
        let mut lines = Vec::new();
        check_against(root.path(), deny, &mut tools, &mut |line| lines.push(line))
    };
    assert!(outcome("", "serde", "{}", DENY));
    assert!(!outcome("leftpad", "serde", "{}", DENY));
    assert!(!outcome("", "ureq", "{}", DENY));
    assert!(!outcome(
        "",
        "serde",
        r#"{"dependencies": {"leftpad": "1"}}"#,
        DENY
    ));
    let expired = "[advisories]\nignore = [\"RUSTSEC-0000-0000\"]\n[licenses]\nallow = []\n";
    assert!(!outcome("", "serde", "{}", expired));
}
