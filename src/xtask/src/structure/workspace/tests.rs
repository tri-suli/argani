use super::super::test_repository::{MANIFEST, TestRepository, crate_manifest};

// req: FR-STR-003 AC 2, FR-STR-003 AC 3, FR-TEC-004 AC 1
#[test]
fn allows_only_the_argani_binary_among_product_crates() {
    let repository = TestRepository::new();
    repository.omits("binary target");
    repository.write("src/crates/argani-core/src/main.rs", "fn main() {}\n");
    repository.reports("structure: only the 'argani' crate may define a binary target among product crates; found one in 'src/crates/argani-core'");
    repository.omits("src/xtask");
}

// req: FR-STR-003 AC 4, FR-ARC-002 AC 1
#[test]
fn enforces_the_dependency_direction() {
    let repository = TestRepository::new();
    repository.write(
        "src/crates/argani-platform/Cargo.toml",
        &crate_manifest("argani-platform", "[dependencies]\nargani-core = { path = \"../argani-core\" }\nxtask = { path = \"../../xtask\" }\n"),
    );
    repository.write("src/xtask/src/lib.rs", "");
    repository.reports("structure: crate 'argani-platform' must not depend on 'argani-core'");
    repository.reports("structure: product crate 'argani-platform' depends on 'xtask'");
}

// req: FR-STR-003 AC 5
#[test]
fn reports_an_unlisted_crate() {
    let repository = TestRepository::new();
    repository.write(
        "src/crates/board-core/Cargo.toml",
        &crate_manifest("board-core", ""),
    );
    repository.write("src/crates/board-core/src/lib.rs", "");
    repository.reports("structure: 'src/crates/board-core' is not a listed product crate");
}

// req: FR-STR-003 AC 7, FR-STR-003 AC 9
#[test]
fn checks_the_default_members() {
    let repository = TestRepository::new();
    repository.write(
        "src/Cargo.toml",
        &MANIFEST.replace("\"crates/argani-core\", ", "\"xtask\", "),
    );
    repository.reports(
        "structure: product crate 'argani-core' is not in default-members of src/Cargo.toml",
    );
    repository.reports("structure: 'xtask' is in default-members of src/Cargo.toml");
}

// req: FR-TEC-002 AC 2, FR-TEC-002 AC 3
#[test]
fn reports_another_rust_version_or_edition() {
    let repository = TestRepository::new();
    repository.write(
        "src/crates/argani-messages/Cargo.toml",
        "[package]\nname = \"argani-messages\"\nversion = \"1.0.0\"\nedition = \"2021\"\nrust-version = \"1.93\"\n",
    );
    repository
        .reports("structure: crate 'argani-messages' has a rust-version other than '1.101.0'");
    repository.reports("'src/crates/argani-messages/Cargo.toml' does not use edition 2024");
}

// req: FR-TEC-003 AC 4
#[test]
fn checks_the_release_profile() {
    let repository = TestRepository::new();
    repository.write(
        "src/Cargo.toml",
        &MANIFEST.replace("strip = true", "panic = \"abort\""),
    );
    repository.reports("does not set profile.release.strip to true");
    repository.reports("sets profile.release.panic");
}

// req: FR-STR-008 AC 2
#[test]
fn reports_test_folders_outside_the_source_tests() {
    let repository = TestRepository::new();
    repository.write("src/crates/argani-core/tests/task_code.rs", "");
    repository
        .reports("structure: 'src/crates/argani-core/tests' is a test folder outside src/tests/");
}

// req: FR-STR-008 AC 3
#[test]
fn requires_a_target_for_every_flow_test() {
    let repository = TestRepository::new();
    repository.write("src/tests/server/feature/task_code.rs", "");
    repository.write("src/tests/server/feature/common/mod.rs", "");
    repository.reports("structure: 'src/tests/server/feature/task_code.rs' is a test file without a [[test]] entry");
    repository.write(
        "src/Cargo.toml",
        &format!("{MANIFEST}\n[[test]]\nname = \"task_code\"\npath = \"tests/server/feature/task_code.rs\"\n"),
    );
    repository.omits("[[test]]");
}

// req: FR-STR-008 AC 4
#[test]
fn requires_the_separate_targets_to_be_disabled() {
    let repository = TestRepository::new();
    repository.write(
        "src/Cargo.toml",
        &format!("{MANIFEST}\n[[test]]\nname = \"end_to_end\"\npath = \"a.rs\"\n\n[[test]]\nname = \"stage_model\"\npath = \"b.rs\"\n"),
    );
    repository
        .reports("structure: the test target 'end_to_end' in src/Cargo.toml must set test = false");
    repository.reports(
        "structure: the test target 'stage_model' in src/Cargo.toml must set test = false",
    );
}

// req: FR-STR-009 AC 21
#[test]
fn limits_the_alias_files_to_the_alias() {
    let repository = TestRepository::new();
    repository.write(
        "src/.cargo/config.toml",
        "[alias]\nxtask = \"run\"\n\n[build]\ntarget-dir = \"out\"\n",
    );
    repository.reports("structure: 'src/.cargo/config.toml' may only define the 'xtask' alias");
}

// req: FR-TEC-020 AC 2
#[test]
fn keeps_tool_configuration_in_one_place() {
    let repository = TestRepository::new();
    repository.write("rustfmt.toml", "");
    repository.write("src/rustfmt.toml", "");
    repository.write("src/app/clippy.toml", "");
    repository.reports("structure: 'rustfmt.toml' is not allowed");
    repository.reports("structure: 'src/rustfmt.toml' is not allowed");
    repository.reports("'src/app/clippy.toml' is a tool configuration file in the wrong place");
}

// req: FR-TEC-024 AC 5
#[test]
fn reports_laravel_dependencies() {
    let repository = TestRepository::new();
    repository.write(
        "src/laravel-rust/Cargo.toml",
        &crate_manifest("laravel-rust", ""),
    );
    repository.write("src/laravel-rust/src/lib.rs", "");
    repository.write(
        "src/crates/argani-core/Cargo.toml",
        &crate_manifest(
            "argani-core",
            "[dependencies]\nlaravel-rust = { path = \"../../laravel-rust\" }\n",
        ),
    );
    repository.reports("depends on the crate 'laravel-rust', whose name starts with 'laravel'");
}

// req: FR-TEC-019
#[test]
fn requires_the_lint_tables_of_every_member() {
    let repository = TestRepository::new();
    repository.write(
        "src/crates/argani-core/Cargo.toml",
        &crate_manifest("argani-core", "").replace("[lints]\nworkspace = true\n", ""),
    );
    repository.reports(
        "structure: 'src/crates/argani-core/Cargo.toml' does not set lints.workspace = true",
    );
    repository.write(
        "src/Cargo.toml",
        &MANIFEST.replace("unwrap_used = \"deny\"", "unwrap_used = \"warn\""),
    );
    repository.reports(
        "structure: 'src/Cargo.toml' does not set workspace.lints.clippy.unwrap_used to \"deny\"",
    );
    repository.write(
        "src/crates/argani-platform/Cargo.toml",
        &crate_manifest("argani-platform", "").replace("undocumented_unsafe_blocks = \"deny\"", ""),
    );
    repository.reports("'src/crates/argani-platform/Cargo.toml' does not set lints.clippy.undocumented_unsafe_blocks to \"deny\"");
}

// req: FR-STR-008 AC 4
#[test]
fn keeps_flow_targets_enabled() {
    let repository = TestRepository::new();
    repository.write("src/tests/server/feature/task_code.rs", "");
    repository.write(
        "src/Cargo.toml",
        &format!("{MANIFEST}\n[[test]]\nname = \"task_code\"\npath = \"tests/server/feature/task_code.rs\"\ntest = false\n"),
    );
    repository.reports(
        "structure: the test target 'task_code' in src/Cargo.toml must not set test = false",
    );
}

// The only reader of hook input is a module of 'argani', which the core cannot reach.
// req: FR-HOK-001 AC 3
#[test]
fn keeps_the_core_away_from_the_crate_that_reads_hook_input() {
    let repository = TestRepository::new();
    repository.write(
        "src/crates/argani-core/Cargo.toml",
        &crate_manifest(
            "argani-core",
            "[dev-dependencies]\nargani = { path = \"../..\" }\n",
        ),
    );
    repository.reports("structure: crate 'argani-core' must not depend on 'argani'");
}
