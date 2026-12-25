use super::super::test_repository::TestRepository;

const NOT_ALLOWED: &str = "runs a CI step that is not allowed";
const CHECK: &str = ".github/workflows/check.yml";

fn workflow(steps: &str) -> String {
    format!(
        "name: check\non: push\njobs:\n  check:\n    runs-on: ubuntu-24.04\n    steps:\n      - uses: actions/checkout@v7\n      - run: npm ci\n        working-directory: src\n      - run: npx playwright install --with-deps --only-shell chromium\n        working-directory: src\n      - run: cargo xtask check\n{steps}"
    )
}

// req: FR-STR-009 AC 2, FR-TEC-016 AC 2
#[test]
fn reports_a_step_that_bypasses_xtask() {
    let repository = TestRepository::new();
    repository.write(CHECK, &workflow(""));
    repository.omits(NOT_ALLOWED);
    repository.write(CHECK, &workflow("      - run: cargo test\n"));
    repository
        .reports("structure: '.github/workflows/check.yml:13' runs a CI step that is not allowed");
    repository.write(
        CHECK,
        &workflow("      - run: cargo xtask check && cargo test\n"),
    );
    repository.reports(NOT_ALLOWED);
    repository.write(
        CHECK,
        &workflow("      - run: |\n          cargo xtask check\n          cargo test\n"),
    );
    repository.reports(NOT_ALLOWED);
}

// req: FR-STR-009 AC 3
#[test]
fn allows_the_listed_steps() {
    let repository = TestRepository::new();
    repository.write(
        CHECK,
        &workflow("      - run: cargo install --locked cargo-deny --version 0.22.3\n"),
    );
    repository.write(
        ".github/workflows/release.yml",
        "jobs:\n  release:\n    steps:\n      - uses: actions/upload-artifact@v4\n",
    );
    repository.omits(NOT_ALLOWED);
}

// req: FR-STR-009 AC 4
#[test]
fn reports_an_action_that_is_not_listed() {
    let repository = TestRepository::new();
    repository.write(CHECK, &workflow("      - uses: some-org/some-action@v1\n"));
    repository.reports(NOT_ALLOWED);
}

// req: FR-STR-009 AC 20
#[test]
fn requires_the_preparation_before_the_check() {
    let repository = TestRepository::new();
    repository.write(
        CHECK,
        "jobs:\n  check:\n    steps:\n      - run: cargo xtask check\n",
    );
    repository.reports("does not run 'cargo xtask check' after its preparation");
}

// req: FR-QAS-020 AC 1
#[test]
fn reports_automatic_retries() {
    let repository = TestRepository::new();
    repository.write(
        "src/playwright.config.ts",
        "export default { retries: 0 };\n",
    );
    repository.omits("retries automatically");
    repository.write(
        "src/playwright.config.ts",
        "export default { retries: 2 };\n",
    );
    repository.reports("structure: 'src/playwright.config.ts:1' retries automatically");
    repository.write(CHECK, &workflow("      - uses: nick-fields/retry@v3\n"));
    repository.reports("structure: '.github/workflows/check.yml:13' retries automatically");
}

// req: FR-STR-009 AC 3
#[test]
fn requires_a_version_for_claude_code() {
    let repository = TestRepository::new();
    repository.write(
        CHECK,
        &workflow("      - run: npm install --global @anthropic-ai/claude-code@2.1.358\n"),
    );
    repository.omits(NOT_ALLOWED);
    repository.write(
        CHECK,
        &workflow("      - run: npm install --global @anthropic-ai/claude-code\n"),
    );
    repository.reports(NOT_ALLOWED);
}

// req: FR-STR-009 AC 20
#[test]
fn requires_the_full_check_in_the_pull_request_workflow() {
    let repository = TestRepository::new();
    repository.write(
        CHECK,
        &workflow("").replace("cargo xtask check", "cargo xtask check --stage structure"),
    );
    repository.reports("does not run 'cargo xtask check' after its preparation");
}

// req: FR-QAS-020 AC 1
#[test]
fn reads_retries_from_typescript_code_only() {
    let repository = TestRepository::new();
    repository.write(
        "src/playwright.config.ts",
        "// Retries stay off: retries: 2 hides a defect.\nexport default { retries: 0 };\n",
    );
    repository.omits("retries automatically");
    for (path, code) in [
        (
            "src/vite.config.ts",
            "export default { test: { retry: 3 } };\n",
        ),
        (
            "src/playwright.config.ts",
            "export default { retries: 0 || 2 };\n",
        ),
        (
            "src/tests/web/e2e/board.test.ts",
            "test.describe.configure({ retries: 2 });\n",
        ),
        (
            "src/tests/web/unit/board.test.ts",
            "test('a', { timeout: 5, retry: 2 }, () => {});\n",
        ),
        (
            "src/xtask/src/check.rs",
            "const TESTS: [&str; 3] = [\"vitest\", \"run\", \"--retry=3\"];\n",
        ),
    ] {
        let repository = TestRepository::new();
        repository.write(path, code);
        repository.reports(&format!("structure: '{path}:1' retries automatically"));
    }
}

// req: FR-QAS-020 AC 1
#[test]
fn reports_the_tests_repeated_after_a_failure() {
    let repeated = |job: &str, step: &str| {
        format!(
            "{}  again:\n    runs-on: ubuntu-24.04\n{job}    steps:\n      - run: cargo xtask check\n{step}",
            workflow("")
        )
    };
    let repository = TestRepository::new();
    repository.write(CHECK, &repeated("    needs: check\n", ""));
    repository.omits("retries automatically");
    for (job, step) in [
        ("    needs: check\n    if: ${{ failure() }}\n", ""),
        ("    needs: check\n    if: always()\n", ""),
        ("    needs: check\n    if: ${{ !success() }}\n", ""),
        ("    needs: check\n    if: ${{ !Cancelled () }}\n", ""),
        ("", "        if: ${{ failure() }}\n"),
        ("", "        continue-on-error: true\n"),
        ("    continue-on-error: true\n", ""),
    ] {
        repository.write(CHECK, &repeated(job, step));
        repository.reports("retries automatically");
    }
}

#[test]
fn allows_a_failure_to_be_ignored_outside_xtask_steps() {
    let repository = TestRepository::new();
    repository.write(
        CHECK,
        &workflow(
            "      - continue-on-error: true\n        run: git diff --quiet HEAD^1 HEAD -- .claude-plugin/marketplace.json\n      - if: ${{ always() }}\n        run: cargo xtask benchmark --gate\n",
        ),
    );
    repository.omits("retries automatically");
}
