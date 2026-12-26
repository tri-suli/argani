use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

use tempfile::TempDir;

use super::*;
use crate::process::Captured;
use crate::structure::test_repository::TestRepository;

const DATA: &str = "src/xtask/data/requirements.json";
const TEMPLATE: &str = ".github/ISSUE_TEMPLATE/release-checklist.md";
const UNIT: &str = "src/app/app.rs";

struct Fixture {
    repository: TestRepository,
    target: TempDir,
}

fn item(id: &str, enforced: bool) -> String {
    row(id, "Disetujui", enforced, "")
}

fn row(id: &str, status: &str, enforced: bool, suites: &str) -> String {
    let verification: Vec<String> = suites
        .split_whitespace()
        .map(|suite| format!(r#"{{"suite": "{suite}", "platforms": "all"}}"#))
        .collect();
    let verification = if verification.is_empty() {
        String::new()
    } else {
        format!(r#", "verification": [{}]"#, verification.join(", "))
    };
    format!(
        r#"{{"id": "{id}", "prd": "PRD-03", "priority": "Must", "status": "{status}", "enforced": {enforced}{verification}}}"#
    )
}

fn data(items: &[String], checklist: &str) -> String {
    format!(
        r#"{{"schemaVersion": 1, "packageVersion": "2.0.0", "items": [{}], "checklist": [{checklist}]}}"#,
        items.join(", ")
    )
}

fn test_with(marker: &str) -> String {
    format!("// {marker}\n#[test]\nfn proves() {{}}\n")
}

impl Fixture {
    fn new(items: &[String]) -> Self {
        let fixture = Self {
            repository: TestRepository::new(),
            target: TempDir::new().unwrap(),
        };
        fixture.repository.write(DATA, &data(items, ""));
        fixture.commit("chore: initialize repository");
        fixture
    }

    /// Writes a test file and the manifest entry that makes Cargo build it.
    fn write_target(&self, file: &str, source: &str) {
        let path = file.strip_prefix("src/tests/server/").unwrap();
        self.repository.write(
            "src/tests/server/fuzz/Cargo.toml",
            &format!("[[test]]\nname = \"a\"\npath = \"../{path}\"\n"),
        );
        self.repository.write(file, source);
    }

    fn git(&self, arguments: &[&str]) {
        self.repository.git(arguments);
    }

    fn commit(&self, message: &str) {
        self.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
    }

    fn head(&self) -> String {
        let output = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(self.repository.path())
            .output()
            .unwrap();
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    }

    fn run_with(&self, ci: Option<&Ci>) -> (bool, String) {
        let mut lines = Vec::new();
        let passed = run(
            self.repository.path(),
            ci,
            self.target.path(),
            &mut |line| {
                lines.push(line);
            },
        );
        (passed, lines.join("\n"))
    }

    #[track_caller]
    fn passes(&self) -> String {
        let (passed, output) = self.run_with(None);
        assert!(passed, "{output}");
        output
    }

    #[track_caller]
    fn fails(&self, expected: &str) -> String {
        let (passed, output) = self.run_with(None);
        assert!(
            !passed && output.contains(expected),
            "{expected:?} in {output}"
        );
        output
    }

    fn report(&self) -> String {
        std::fs::read_to_string(self.target.path().join("requirements-trace.md")).unwrap()
    }
}

fn push(before: &str, ref_name: &str) -> Ci {
    Ci {
        event: "push".into(),
        base_ref: String::new(),
        ref_name: ref_name.into(),
        ref_type: "branch".into(),
        before: before.into(),
    }
}

// req: FR-QAS-002 AC 1
#[test]
fn an_enforced_requirement_needs_a_test() {
    let fixture = Fixture::new(&[item("FR-ART-019", true)]);
    fixture.fails("'FR-ART-019' is enforced but has no enabled test");
    fixture
        .repository
        .write(UNIT, &test_with("req: FR-ART-019 AC 2"));
    fixture.passes();

    let fixture = Fixture::new(&[item("FR-ART-019", false)]);
    let output = fixture.passes();
    assert!(
        output.contains("not yet enforced (1): FR-ART-019"),
        "{output}"
    );
}

// req: FR-QAS-002 AC 2
#[test]
fn an_unknown_identifier_names_the_file_and_line() {
    let fixture = Fixture::new(&[item("FR-ART-019", false)]);
    fixture
        .repository
        .write(UNIT, &format!("\n{}", test_with("req: FR-ART-999")));
    fixture.fails("'src/app/app.rs:2' names the unknown requirement 'FR-ART-999'");
}

#[test]
fn removed_identifiers_and_malformed_markers_fail() {
    let fixture = Fixture::new(&[row("FR-ART-019", "Dihapus", false, "")]);
    fixture
        .repository
        .write(UNIT, &test_with("req: FR-ART-019"));
    fixture.fails("names the removed requirement 'FR-ART-019'");

    for marker in ["req: FR-ART-019 AC 0", "req: FR-ART-19", "req: ", "bug: 12"] {
        fixture.repository.write(UNIT, &test_with(marker));
        fixture.fails("'src/app/app.rs:1' has a malformed marker");
    }
    // A marker without a test is validated too.
    fixture
        .repository
        .write(UNIT, "// req: FR-ART-999\nfn helper() {}\n");
    fixture.fails("unknown requirement 'FR-ART-999'");
}

// req: FR-QAS-002 AC 3
#[test]
fn an_enforced_flag_cannot_be_turned_off() {
    let fixture = Fixture::new(&[item("FR-ART-019", true)]);
    fixture
        .repository
        .write(DATA, &data(&[item("FR-ART-019", false)], ""));
    fixture.fails("'FR-ART-019' was enforced at the base commit");
    // Removing the item turns the flag off too, also when the change is committed on a work branch.
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    fixture.git(&["checkout", "--quiet", "-b", "feature/drop"]);
    fixture.repository.write(DATA, &data(&[], ""));
    fixture.commit("chore: drop the item");
    fixture.fails("'FR-ART-019' was enforced at the base commit");
}

// req: FR-QAS-002 AC 4
#[test]
fn every_checklist_marker_must_be_in_the_template() {
    let items = [item("NFR-UXF-001", true), item("FR-REL-012", false)];
    let fixture = Fixture::new(&items);
    let checklist = r#""req: NFR-UXF-001", "req: FR-REL-012 AC 1""#;
    fixture.repository.write(DATA, &data(&items, checklist));
    fixture.repository.write(
        TEMPLATE,
        "| 1 | Accessibility | `req: NFR-UXF-001` | | |\n| 2 | Notes | `req: FR-REL-012` | | |\n",
    );
    let output = fixture.fails("is missing the marker 'req: FR-REL-012 AC 1'");
    assert!(!output.contains("NFR-UXF-001' is enforced"), "{output}");
}

// req: FR-QAS-020 AC 2
#[test]
fn a_disabled_test_is_no_evidence() {
    let fixture = Fixture::new(&[item("FR-BRD-013", true)]);
    for source in [
        "// req: FR-BRD-013\n#[test]\n#[ignore]\nfn proves() {}\n",
        "// req: FR-BRD-013\n#[ignore = \"flaky, #1\"]\n#[test]\nfn proves() {}\n",
        "// req: FR-BRD-013\n#[test]\n#[cfg_attr(unix, ignore)]\nfn proves() {}\n",
        "// req: FR-BRD-013\n#[cfg(any())]\n#[test]\nfn proves() {}\n",
        "// req: FR-BRD-013\nfn helper() {}\n",
        "// req: FR-BRD-013\n\n#[test]\nfn proves() {}\n",
        "/*\n// req: FR-BRD-013\n#[test]\nfn proves() {}\n*/\n",
        "const SOURCE: &str = \"\n// req: FR-BRD-013\n#[test]\nfn proves() {}\n\";\n",
    ] {
        fixture.repository.write(UNIT, source);
        fixture.fails("'FR-BRD-013' is enforced but has no enabled test");
    }
    fixture.repository.write(
        UNIT,
        "#[cfg(unix)]\n// req: FR-BRD-013\n#[tokio::test]\nasync fn proves() {}\n",
    );
    fixture.passes();
}

#[test]
fn disabled_office_tests_are_no_evidence() {
    const OFFICE: &str = "src/tests/web/e2e/board.test.ts";
    let fixture = Fixture::new(&[item("FR-BRD-013", true)]);
    let marker = "// req: FR-BRD-013\n";
    for source in [
        format!("{marker}it.skip('a', () => {{}});\n"),
        format!("{marker}test.fixme('a', async () => {{}});\n"),
        format!("{marker}it.todo('a');\n"),
        format!("{marker}xit('a', () => {{}});\n"),
        format!("{marker}it('a', {{ skip: true }}, () => {{}});\n"),
        format!("{marker}it.skipIf(true)('a', () => {{}});\n"),
        format!("describe.skip('s', () => {{\n{marker}it('a', () => {{}});\n}});\n"),
        format!("test.describe.fixme('s', () => {{\n{marker}test('a', () => {{}});\n}});\n"),
        format!("{marker}test('a', async () => {{\n  test.fixme();\n}});\n"),
        format!(
            "test.describe('s', () => {{\n  test.skip();\n{marker}test('a', () => {{}});\n}});\n"
        ),
        format!("{marker}const name = 'a';\n"),
    ] {
        fixture.repository.write(OFFICE, &source);
        fixture.fails("'FR-BRD-013' is enforced but has no enabled test");
    }
    for source in [
        format!(
            "{marker}test('a', async ({{ browserName }}) => {{\n  test.skip(browserName === 'firefox', 'why');\n}});\n"
        ),
        format!("for (const one of all) {{\n  {marker}  test(`a ${{one}}`, () => {{}});\n}}\n"),
        format!("{marker}it.each([1])('a', () => {{}});\n"),
        format!("it.skip('b', () => {{}});\n{marker}it('a', () => {{}});\n"),
    ] {
        fixture.repository.write(OFFICE, &source);
        fixture.passes();
    }
}

#[test]
fn a_verification_row_needs_a_test_in_its_suite() {
    let fixture = Fixture::new(&[row("NFR-ART-001", "Disetujui", true, "nightly weekly")]);
    fixture
        .repository
        .write(UNIT, &test_with("req: NFR-ART-001"));
    fixture.fails("has no test in the 'nightly' suite");
    fixture.fails("has no test in the 'weekly' suite");

    let tests = format!(
        "{}{}",
        test_with("req: NFR-ART-001, suite: nightly"),
        test_with("req: NFR-ART-001 suite: weekly")
    );
    fixture.repository.write(UNIT, &tests);
    fixture.passes();
    assert!(fixture.report().contains("src/app/app.rs:3 (nightly)"));
}

#[test]
fn suites_follow_the_test_location() {
    let fixture = Fixture::new(&[row("NFR-ART-001", "Disetujui", true, "pr nightly release")]);
    fixture.write_target(
        "src/tests/server/feature/stage_model.rs",
        &test_with("req: NFR-ART-001"),
    );
    fixture.passes();
    fixture
        .repository
        .remove("src/tests/server/feature/stage_model.rs");
    fixture.write_target(
        "src/tests/server/fuzz/fuzz_targets/parser.rs",
        "// req: NFR-ART-001\nfuzz_target!(|data: &[u8]| {});\n",
    );
    fixture.fails("has no test in the 'pr' suite");
}

#[test]
fn a_checklist_item_covers_release_verification_only() {
    let fixture = Fixture::new(&[row("FR-AGT-018", "Disetujui", true, "release")]);
    fixture.repository.write(
        TEMPLATE,
        "| 10 | Contracts | `req: FR-AGT-018 AC 1` | | |\n",
    );
    fixture.passes();
    fixture.repository.write(
        DATA,
        &data(&[row("FR-AGT-018", "Disetujui", true, "pr")], ""),
    );
    fixture.fails("has no test in the 'pr' suite");
}

#[test]
fn a_data_file_of_another_shape_fails() {
    let fixture = Fixture::new(&[]);
    let good = item("FR-ART-019", false);
    for items in [
        vec![good.replace(r#""priority": "Must", "#, "")],
        vec![good.replace("Must", "High")],
        vec![good.replace(r#""enforced": false"#, r#""enforced": false, "note": 1"#)],
        vec![good.replace("FR-ART-019", "ART-019")],
        vec![good.clone(), good.clone()],
    ] {
        fixture.repository.write(DATA, &data(&items, ""));
        fixture.fails("traceability: 'src/xtask/data/requirements.json'");
    }
}

// req: FR-QAS-014 AC 1
#[test]
fn a_fix_commit_needs_a_test_for_its_issue() {
    for subject in ["fix: repair", "fix(board-ui)!: repair"] {
        let fixture = Fixture::new(&[]);
        fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
        fixture.commit(&format!("{subject}\n\nCloses #7."));
        fixture.fails("issue #7 has no enabled test marked 'bug: #7'");
        fixture.repository.write(UNIT, &test_with("bug: #7"));
        fixture.passes();
    }
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: typo in a workflow\n\nSee #7.\n\nFix-exempt: only CI is affected");
    let output = fixture.passes();
    assert!(
        output.contains("is exempt: only CI is affected"),
        "{output}"
    );
}

// req: FR-QAS-014 AC 3
#[test]
fn a_fix_commit_without_an_issue_fails() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: repair #3 in the subject only");
    let commit = fixture.head();
    fixture.fails(&format!(
        "commit {} 'fix: repair #3 in the subject only' names no issue",
        &commit[..12]
    ));
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: typo\n\nFix-exempt: -");
    fixture.fails("names no issue");
}

// req: FR-QAS-014 AC 4
#[test]
fn a_follow_up_commit_can_refer_or_exempt() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: repair");
    let commit = fixture.head();
    fixture.repository.write(UNIT, &test_with("bug: #9"));
    fixture.commit(&format!(
        "test: cover it\n\nFix-reference: {} #9",
        &commit[..10]
    ));
    fixture.passes();

    let fixture = Fixture::new(&[]);
    fixture.commit("fix: repair");
    let commit = fixture.head();
    fixture.commit(&format!(
        "docs: note\n\nFix-exempt: {commit} documentation only"
    ));
    fixture.passes();
}

// req: FR-QAS-002 AC 6
#[test]
fn a_new_hotfix_branch_is_checked_from_its_merge_base_with_main() {
    let fixture = Fixture::new(&[]);
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    fixture.commit("fix: already on main");
    fixture.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    fixture.git(&["checkout", "--quiet", "-b", "hotfix/v1.0.1"]);
    fixture.commit("fix: new on the hotfix");
    fixture.git(&["update-ref", "refs/remotes/origin/hotfix/v1.0.1", "HEAD"]);
    let new_branch = push(&"0".repeat(40), "hotfix/v1.0.1");
    let (passed, output) = fixture.run_with(Some(&new_branch));
    assert!(!passed && output.contains("new on the hotfix"), "{output}");
    assert!(!output.contains("already on main"), "{output}");
}

#[test]
fn the_base_commit_follows_the_event() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: old");
    let before = fixture.head();
    fixture.git(&["tag", "v1.0.0"]);
    fixture.commit("fix: new");
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    // On a developer machine the base is origin/<branch>, so nothing is new here.
    fixture.passes();
    // Without that ref the range starts at the first commit.
    fixture.git(&["update-ref", "-d", "refs/remotes/origin/develop"]);
    assert!(fixture.fails("fix: new").contains("fix: old"));

    fixture.git(&["update-ref", "refs/remotes/origin/develop", &before]);
    let pull_request = Ci {
        event: "pull_request".into(),
        base_ref: "develop".into(),
        ref_name: "7/merge".into(),
        ref_type: "branch".into(),
        before: String::new(),
    };
    let tag = Ci {
        ref_type: "tag".into(),
        ..push("", "v1.0.1-rc.1")
    };
    for ci in [push(&before, "develop"), pull_request, tag] {
        let (passed, output) = fixture.run_with(Some(&ci));
        assert!(!passed && output.contains("fix: new"), "{output}");
        assert!(!output.contains("fix: old"), "{output}");
    }
}

#[test]
fn git_errors_and_shallow_clones_are_reported() {
    let fixture = Fixture::new(&[]);
    let unknown_target = Ci {
        event: "pull_request".into(),
        base_ref: "gone".into(),
        ..push("", "7/merge")
    };
    let (passed, output) = fixture.run_with(Some(&unknown_target));
    assert!(
        !passed && output.contains("cannot find the base commit"),
        "{output}"
    );

    fixture.commit("chore: second");
    let clone = TempDir::new().unwrap();
    let source = format!("file://{}", fixture.repository.path().display());
    let status = Command::new("git")
        .args(["clone", "--quiet", "--depth", "1", &source, "."])
        .current_dir(clone.path())
        .status()
        .unwrap();
    assert!(status.success());
    let mut lines = Vec::new();
    let passed = run(clone.path(), None, fixture.target.path(), &mut |line| {
        lines.push(line);
    });
    assert!(!passed && lines.join("\n").contains("shallow"), "{lines:?}");
}

#[test]
fn the_report_lists_every_identifier() {
    let fixture = Fixture::new(&[item("FR-ART-019", false), item("FR-ART-020", false)]);
    fixture
        .repository
        .write(UNIT, &test_with("req: FR-ART-019"));
    let output = fixture.passes();
    let path = fixture.target.path().join("requirements-trace.md");
    assert!(output.contains(&path.display().to_string()), "{output}");
    let report = fixture.report();
    assert!(
        report.contains("| FR-ART-019 | Must | Disetujui | no | src/app/app.rs:3 (pr) |"),
        "{report}"
    );
    assert!(
        report.contains("| FR-ART-020 | Must | Disetujui | no | **no test** |"),
        "{report}"
    );
}

// req: FR-REL-010 AC 2
#[test]
fn the_real_checklist_template_names_only_known_identifiers() {
    let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2) else {
        panic!("no repository root");
    };
    // The test repository has no tests, so only the identifiers matter here.
    let data = std::fs::read_to_string(root.join(DATA)).unwrap();
    let fixture = Fixture::new(&[]);
    fixture.repository.write(
        DATA,
        &data.replace(r#""enforced": true"#, r#""enforced": false"#),
    );
    fixture.repository.write(
        TEMPLATE,
        &std::fs::read_to_string(root.join(TEMPLATE)).unwrap(),
    );
    fixture.passes();
}

#[test]
fn a_disabling_wrapper_disables_every_test_inside() {
    let fixture = Fixture::new(&[item("FR-BRD-013", true)]);
    let test = test_with("req: FR-BRD-013");
    for source in [
        format!("#[cfg(any())]\nmod tests {{\n{test}}}\n"),
        format!("#![cfg(any())]\n{test}"),
        format!("mod tests {{\n#![cfg(false)]\n{test}}}\n"),
        format!("#[cfg(false)]\nmod tests {{\n{test}}}\n"),
        format!("#[cfg(not(test))]\nmod tests {{\n{test}}}\n"),
        format!(
            "#[cfg(all(test, any()))]\n#[allow(unused)]\nmod tests {{\nmod inner {{\n{test}}}\n}}\n"
        ),
    ] {
        fixture.repository.write(UNIT, &source);
        fixture.fails("'FR-BRD-013' is enforced but has no enabled test");
    }
    for source in [
        format!("#[cfg(test)]\nmod tests {{\n{test}}}\n"),
        format!("#[cfg(not(windows))]\nmod tests {{\n{test}}}\n"),
        format!("#[cfg(any())]\nmod gone {{}}\n{test}"),
        format!("#[cfg(any())]\nuse std::fmt;\nmod tests {{\n{test}}}\n"),
        format!("struct A {{\n#[cfg(any())]\nfield: u8\n}}\nmod tests {{\n{test}}}\n"),
        format!("mod gone {{\n#![cfg(any())]\n}}\n{test}"),
    ] {
        fixture.repository.write(UNIT, &source);
        fixture.passes();
    }
}

#[test]
fn a_forced_push_is_checked_from_the_fork_point() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: rewritten");
    let gone = "1".repeat(40);
    let (passed, output) = fixture.run_with(Some(&push(&gone, "develop")));
    assert!(!passed && output.contains("fix: rewritten"), "{output}");
    assert!(!output.contains("cannot find"), "{output}");
}

#[test]
fn a_reference_is_checked_even_when_its_commit_is_outside_the_range() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: old");
    let old = fixture.head();
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    fixture.commit(&format!(
        "test: cover it\n\nFix-reference: {} #9",
        &old[..10]
    ));
    fixture.fails("issue #9 has no enabled test marked 'bug: #9'");
    fixture.repository.write(UNIT, &test_with("bug: #9"));
    fixture.passes();

    fixture.commit("test: typo\n\nFix-reference: 0123456789 #9");
    fixture.fails("refers to the unknown commit '0123456789'");
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    fixture.commit("test: no number\n\nFix-reference: 0123456789");
    fixture.fails("has a malformed 'Fix-reference' trailer");
}

fn variables(pairs: &[(&str, &str)]) -> impl Fn(&str) -> String + use<> {
    let pairs: Vec<(String, String)> = pairs
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect();
    move |name| {
        pairs
            .iter()
            .find(|(wanted, _)| wanted == name)
            .map(|(_, value)| value.clone())
            .unwrap_or_default()
    }
}

/// Answers `cargo metadata` with a target directory.
struct Metadata(String);

impl Toolbox for Metadata {
    fn output(&mut self, _: &Path, _: &[&str]) -> Option<Captured> {
        Some(Captured {
            code: Some(0),
            stdout: serde_json::json!({ "target_directory": self.0 }).to_string(),
            stderr: String::new(),
        })
    }

    fn run_with(&mut self, _: &Path, _: &[&str], _: &[(&str, &OsStr)]) -> bool {
        false
    }
}

#[test]
fn the_command_follows_a_push_event_and_returns_its_result() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: old");
    let before = fixture.head();
    fixture.commit("fix: new");
    let after = fixture.head();
    // The checkout of a push has origin/<branch> at the pushed commit.
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    let payload = fixture.target.path().join("event.json");
    let event = serde_json::json!({
        "ref": "refs/heads/develop",
        "before": before,
        "after": after,
        "created": false,
        "forced": false,
        "commits": [{ "id": after, "message": "fix: new" }],
        "head_commit": { "id": after },
        "pusher": { "name": "test" },
    });
    std::fs::write(&payload, event.to_string()).unwrap();
    let payload = payload.display().to_string();
    let read = variables(&[
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_EVENT_NAME", "push"),
        ("GITHUB_EVENT_PATH", &payload),
        ("GITHUB_REF_NAME", "develop"),
        ("GITHUB_REF_TYPE", "branch"),
    ]);
    let mut tools = Metadata(fixture.target.path().display().to_string());
    let mut run_command = |read: &dyn Fn(&str) -> String| {
        let mut out = Vec::new();
        let code = command(fixture.repository.path(), read, &mut tools, &mut out);
        (code, String::from_utf8(out).unwrap())
    };

    let (code, output) = run_command(&read);
    assert_eq!(code, 1, "{output}");
    assert!(
        output.contains("fix: new") && !output.contains("fix: old"),
        "{output}"
    );
    // Outside of GitHub Actions the base is origin/<branch>, so nothing is new.
    let (code, output) = run_command(&variables(&[]));
    assert_eq!(code, 0, "{output}");
}

#[test]
fn the_base_data_is_read_loosely() {
    let fixture = Fixture::new(&[]);
    let older = r#"{"schemaVersion": 0, "items": [{"id": "FR-ART-019", "enforced": true}]}"#;
    fixture.repository.write(DATA, older);
    fixture.commit("chore: older format");
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    fixture
        .repository
        .write(DATA, &data(&[item("FR-ART-019", false)], ""));
    fixture.fails("'FR-ART-019' was enforced at the base commit");

    fixture.repository.write(DATA, "{ broken");
    fixture.commit("chore: break it");
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    fixture.repository.write(DATA, &data(&[], ""));
    let output = fixture.passes();
    assert!(
        output.contains("at the base commit cannot be read"),
        "{output}"
    );
}

#[test]
fn only_checklist_items_of_the_template_carry_markers() {
    let fixture = Fixture::new(&[item("FR-REL-012", true)]);
    fixture.repository.write(
        TEMPLATE,
        "Write `req: FR-ART-999` in each row.\n<!-- req: FR-ART-999 -->\n<!--\n| 1 | a | `req: FR-REL-012` | | |\n-->\n| 2 | b <!-- req: FR-ART-999 --> | c | | |\n",
    );
    let output = fixture.fails("'FR-REL-012' is enforced but has no enabled test");
    assert!(!output.contains("FR-ART-999"), "{output}");
}

#[test]
fn a_hexadecimal_word_is_not_an_issue_number() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: colour\n\nUse #123abc.");
    fixture.fails("names no issue; before the push add 'Fix-exempt: <reason>' to its body");
}

#[test]
fn an_unconditional_vitest_skip_disables_the_test() {
    const OFFICE: &str = "src/tests/web/unit/board.test.ts";
    let fixture = Fixture::new(&[item("FR-BRD-013", true)]);
    let marker = "// req: FR-BRD-013\n";
    for source in [
        format!("{marker}it('a', (ctx) => {{\n  ctx.skip();\n}});\n"),
        format!(
            "{marker}it('a', async (context) => {{\n  await load();\n  context.skip('later');\n}});\n"
        ),
        format!("{marker}it('a', ({{ skip }}) => {{\n  skip();\n}});\n"),
        format!("{marker}it('a', ({{ skip }}) => skip());\n"),
    ] {
        fixture.repository.write(OFFICE, &source);
        fixture.fails("'FR-BRD-013' is enforced but has no enabled test");
    }
    for source in [
        format!("{marker}it('a', (ctx) => {{\n  if (slow) ctx.skip();\n}});\n"),
        format!("{marker}it('a', (ctx) => {{\n  if (slow) {{\n    ctx.skip();\n  }}\n}});\n"),
        format!("{marker}it('a', ({{ skip }}) => {{\n  skip(slow, 'why');\n}});\n"),
        format!("{marker}it('a', () => {{\n  queue.skip();\n}});\n"),
    ] {
        fixture.repository.write(OFFICE, &source);
        fixture.passes();
    }
}

// The cases below pin behaviour that a small change of the code could break unnoticed.

#[test]
fn a_disabled_test_proves_no_defect_and_a_trailer_names_one_commit() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: first\n\nCloses #7.");
    fixture
        .repository
        .write(UNIT, "// bug: #7\n#[test]\n#[ignore]\nfn proves() {}\n");
    fixture.fails("issue #7 has no enabled test");

    let fixture = Fixture::new(&[]);
    fixture.commit("fix: first");
    let first = fixture.head();
    fixture.commit("fix: second");
    fixture.commit(&format!(
        "docs: note\n\nFix-exempt: {first} documentation only"
    ));
    let output = fixture.fails("'fix: second' names no issue");
    assert!(!output.contains("'fix: first' names no issue"), "{output}");
}

#[test]
fn a_tag_is_checked_from_the_highest_earlier_release() {
    let fixture = Fixture::new(&[]);
    fixture.commit("fix: before nine");
    fixture.git(&["tag", "v1.9.0"]);
    fixture.commit("fix: before ten");
    fixture.git(&["tag", "v1.10.0"]);
    fixture.commit("fix: after ten");
    fixture.git(&["tag", "v1.11.0"]);
    let tag = Ci {
        ref_type: "tag".into(),
        ..push("", "v1.11.0")
    };
    let (passed, output) = fixture.run_with(Some(&tag));
    assert!(!passed && output.contains("fix: after ten"), "{output}");
    assert!(!output.contains("fix: before"), "{output}");
}

#[test]
fn the_merge_base_is_used_not_the_tip_of_the_source_branch() {
    let fixture = Fixture::new(&[item("FR-ART-019", false)]);
    fixture.git(&["checkout", "--quiet", "-b", "feature/work"]);
    fixture.git(&["checkout", "--quiet", "develop"]);
    fixture
        .repository
        .write(DATA, &data(&[item("FR-ART-019", true)], ""));
    fixture.commit("chore: enforced later");
    fixture.git(&["update-ref", "refs/remotes/origin/develop", "HEAD"]);
    fixture.git(&["checkout", "--quiet", "feature/work"]);
    fixture.passes();
    let pull_request = Ci {
        event: "pull_request".into(),
        base_ref: "develop".into(),
        ..push("", "7/merge")
    };
    let (passed, output) = fixture.run_with(Some(&pull_request));
    assert!(passed, "{output}");
}

#[test]
fn equal_checklist_entries_need_one_item_each() {
    let items = [item("FR-REL-012", false)];
    let fixture = Fixture::new(&items);
    let checklist = r#""req: FR-REL-012", "req: FR-REL-012""#;
    fixture.repository.write(DATA, &data(&items, checklist));
    fixture
        .repository
        .write(TEMPLATE, "| 1 | a | `req: FR-REL-012` | | |\n");
    fixture.fails("is missing the marker 'req: FR-REL-012'");
}

#[test]
fn suite_markers_and_locations() {
    let fixture = Fixture::new(&[row("NFR-ART-001", "Disetujui", true, "release")]);
    fixture.fails("'NFR-ART-001' is enforced but has no enabled test");

    let fixture = Fixture::new(&[row("NFR-ART-001", "Disetujui", true, "pr")]);
    fixture
        .repository
        .write(UNIT, &test_with("req: NFR-ART-001, suite: release"));
    fixture.fails("has no test in the 'pr' suite");
    assert!(fixture.report().contains("src/app/app.rs:3 (release)"));

    let fixture = Fixture::new(&[row("NFR-ART-001", "Disetujui", true, "pr nightly")]);
    fixture.write_target(
        "src/tests/server/feature/stage_conformance/main.rs",
        &test_with("req: NFR-ART-001"),
    );
    fixture.passes();
}

#[test]
fn fixtures_other_versions_and_other_commit_types_are_left_alone() {
    let fixture = Fixture::new(&[]);
    fixture.repository.write(
        "src/tests/server/fixtures/case/invalid-marker.rs",
        &test_with("req: FR-ART-999"),
    );
    fixture.commit("perf: faster");
    fixture.passes();

    fixture.repository.write(
        DATA,
        &data(&[], "").replace(r#""schemaVersion": 1"#, r#""schemaVersion": 2"#),
    );
    fixture.fails("schemaVersion must be 1");
}

// req: FR-QAS-002 AC 1
#[test]
fn a_marker_above_a_test_in_a_comment_does_not_pass_to_the_next_test() {
    use crate::structure::tokens::Language::{Rust, TypeScript};
    let owned = |source: &str, language| markers::scan(source, language)[0].test.is_some();
    let marker = "// req: FR-BRD-013\n";
    let next = "#[test]\nfn other() {}\n";
    assert!(owned(&format!("{marker}// Explains it.\n{next}"), Rust));
    for comment in ["// #[test]\n// fn old() {}\n", "// pub async fn old() {}\n"] {
        assert!(
            !owned(&format!("{marker}{comment}{next}"), Rust),
            "{comment}"
        );
    }
    let next = "test('other', () => {});\n";
    assert!(owned(&format!("{marker}{next}"), TypeScript));
    for comment in [
        "// test('old', () => {});\n",
        "// it.only('old', () => {});\n",
    ] {
        assert!(
            !owned(&format!("{marker}{comment}{next}"), TypeScript),
            "{comment}"
        );
    }
}

// req: FR-QAS-001 AC 1
#[test]
fn a_test_that_never_runs_fails_and_is_named() {
    let office = "test.each([1])('shows the board', () => {});\n";
    for (file, source, name) in [
        ("src/app/cli/lost.rs", "#[test]\nfn lost() {}\n", "lost"),
        (
            "src/tests/server/feature/board.rs",
            "#[test]\nfn board() {}\n",
            "board",
        ),
        ("src/tests/web/unit/board.ts", office, "shows the board"),
        (
            "src/tests/web/other/board.test.ts",
            office,
            "shows the board",
        ),
    ] {
        let fixture = Fixture::new(&[item("FR-BRD-013", true)]);
        let marked = format!("// req: FR-BRD-013 AC 1\n{source}");
        for source in [source, &marked] {
            fixture.repository.write(file, source);
            fixture.fails(&format!("the test '{name}' never runs: '{file}' "));
            fixture.fails("'FR-BRD-013' is enforced but has no enabled test");
        }
    }
}
