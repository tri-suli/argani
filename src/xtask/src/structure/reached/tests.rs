use super::super::test_repository::TestRepository;

const TEST: &str = "#[test]\nfn a() {}\n";
const UNREACHED: &str = "is not part of any crate";

// req: FR-QAS-001 AC 1
#[test]
fn reports_a_rust_file_that_no_module_loads() {
    let repository = TestRepository::new();
    let file = "src/crates/argani-core/src/board/tests.rs";
    repository.write(file, TEST);
    repository.reports(&format!("structure: '{file}' {UNREACHED}"));
    // A file that only another unreached file loads is unreached as well.
    repository.write("src/crates/argani-core/src/board.rs", "mod tests;\n");
    repository.reports(&format!("structure: '{file}' {UNREACHED}"));
    repository.write(
        "src/crates/argani-core/src/lib.rs",
        "//! Core.\n#[cfg(test)]\npub(crate) mod board;\n",
    );
    repository.omits(UNREACHED);
}

#[test]
fn follows_path_attributes_folders_and_test_targets() {
    let repository = TestRepository::new();
    repository.write(
        "src/crates/argani-core/src/lib.rs",
        "//! Core.\n#[cfg_attr(unix, path = \"system/unix.rs\")]\n#[cfg_attr(windows, path = \"system/windows.rs\")]\nmod system;\nmod task;\n",
    );
    for file in ["system/unix.rs", "system/windows.rs", "task/mod.rs"] {
        repository.write(&format!("src/crates/argani-core/src/{file}"), "");
    }
    repository.write("src/crates/argani-core/src/task/mod.rs", "mod code;\n");
    repository.write("src/crates/argani-core/src/task/code.rs", "");
    repository.write("src/tests/server/fixtures/broken/source.rs", TEST);
    repository.omits(UNREACHED);
    let flow = "src/tests/server/feature/common/directory.rs";
    repository.write(flow, "");
    repository.reports(&format!("structure: '{flow}' {UNREACHED}"));
}

// req: FR-QAS-001 AC 1
#[test]
fn reports_an_office_test_in_a_file_that_vitest_skips() {
    let repository = TestRepository::new();
    let file = "src/tests/web/unit/board.ts";
    repository.write(file, "export const pattern = /a/.test('a');\n");
    repository.omits("never runs");
    repository.write(
        file,
        "export const test = base.extend({}); test.extend({});\n",
    );
    repository.omits("never runs");
    for call in ["test(", "it.only(", "test.each([1])("] {
        repository.write(file, &format!("{call}'shows the board', () => {{}});\n"));
        repository.reports(&format!("structure: '{file}' holds a test that never runs"));
    }
}
