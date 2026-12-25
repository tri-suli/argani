use super::super::test_repository::TestRepository;

const CORE: &str = "src/crates/argani-core/src/lib.rs";

// req: FR-STR-004 AC 2
#[test]
fn reports_embedding_outside_the_embed_folder() {
    let repository = TestRepository::new();
    repository.write(
        CORE,
        "const PAGE: &str = include_str!(\"../../../resources/views/index.html\");\n",
    );
    repository.reports(
        "structure: 'src/crates/argani-core/src/lib.rs:1' embeds a file outside the embed folder",
    );
    repository.write(
        CORE,
        "const SPEC: &str = include_str!(\"../resources/templates/spec.md\");\n",
    );
    repository.write(
        "src/app/app.rs",
        "#[derive(RustEmbed)]\n#[folder = \"public/build/\"]\nstruct Assets;\n",
    );
    repository.omits("embed folder");
}

// req: FR-TEC-007 AC 3, FR-TEC-009 AC 1, NFR-ARC-003, FR-ARC-002 AC 2
#[test]
fn keeps_operating_system_code_in_the_platform_crate() {
    let repository = TestRepository::new();
    let code = "use std::os::{unix::process::CommandExt};\n#[cfg(target_os = \"linux\")]\nfn a() { rustix::process::setsid(); command.pre_exec(f); std::process::Command::new(\"xdg-open\"); }\n";
    repository.write("src/crates/argani-platform/src/lib.rs", code);
    repository.omits("operating system");
    repository.write(CORE, code);
    for what in [
        "std::os::unix",
        "target_os",
        "rustix",
        "pre_exec",
        "xdg-open",
    ] {
        repository.reports(&format!(
            "uses '{what}', which depends on the operating system"
        ));
    }
    repository.write(CORE, "use std::os;\nfn a() { os::fd::x(); }\n");
    repository.reports("uses 'std::os', which depends on the operating system");
}

// req: FR-TEC-009 AC 1
#[test]
fn ignores_test_code_and_comments() {
    let repository = TestRepository::new();
    repository.write(
        CORE,
        "// std::os::unix\nconst A: &str = \"cfg(unix)\";\n#[cfg(test)]\nmod tests {\n    use std::os::unix::fs::PermissionsExt;\n}\n",
    );
    repository.omits("operating system");
}

// req: FR-TEC-004 AC 3
#[test]
fn creates_the_async_runtime_only_in_the_server() {
    let repository = TestRepository::new();
    repository.write("src/app/office/server.rs", "use tokio::runtime::Builder;\n");
    repository.omits("async runtime");
    repository.write(
        "src/app/cli/loopback_client.rs",
        "#[tokio::main]\nasync fn main() {}\n",
    );
    repository.reports("'src/app/cli/loopback_client.rs:1' creates an async runtime");
}

// req: FR-TEC-017 AC 6
#[test]
fn allows_one_loopback_connection_to_a_constant_address() {
    let repository = TestRepository::new();
    let client = "src/app/cli/loopback_client.rs";
    repository.write(client, "const HOST: &str = \"127.0.0.1\";\nfn a(port: u16) { std::net::TcpStream::connect((HOST, port)); }\n");
    repository.omits("connect");
    repository.write(
        client,
        "fn a(host: &str) { std::net::TcpStream::connect(host); }\n",
    );
    repository.reports("does not connect to a constant 127.0.0.1 address");
    repository.write(client, "");
    repository.write(
        "src/app/app.rs",
        "use std::net::TcpStream;\nfn a() { TcpStream::connect(\"127.0.0.1:1\"); }\n",
    );
    repository.reports("'src/app/app.rs:2' opens a connection outside the single call");
}

// req: FR-TEC-010 AC 4
#[test]
fn requires_core_calls_to_run_off_the_runtime() {
    let repository = TestRepository::new();
    let controller = "src/app/office/controllers/board.rs";
    repository.write(controller, "use argani_core::board;\nasync fn show() { spawn_blocking(move || board::render()).await; }\n");
    repository.omits("spawn_blocking");
    repository.write(
        controller,
        "use argani_core::board;\nasync fn show() { board::render(); }\n",
    );
    repository.reports("calls argani_core outside spawn_blocking");
}

// req: FR-ARC-002 AC 1
#[test]
fn keeps_the_interface_layer_away_from_the_file_functions() {
    let repository = TestRepository::new();
    let app = "src/app/cli/result.rs";
    repository.write(app, "use argani_platform::lock::LockError;\n");
    repository.write(CORE, "use argani_platform::file::write_atomic;\n");
    repository.omits("file functions of argani-platform");
    for code in [
        "use argani_platform::file::write_atomic;\n",
        "use argani_platform::{file, lock::LockError};\n",
        "use argani_platform::*;\n",
        "fn a() { argani_platform::file::append_line(path, line, true); }\n",
    ] {
        repository.write(app, code);
        repository.reports("'src/app/cli/result.rs:1' uses the file functions of argani-platform");
    }
}

// req: FR-ARC-002 AC 3
#[test]
fn reads_hook_input_fields_only_in_the_hook_module() {
    let repository = TestRepository::new();
    repository.write(
        "src/app/hook/input.rs",
        "struct Input { tool_name: String }\n",
    );
    repository.omits("hook input field");
    repository.write(CORE, "fn a(v: &Value) { v.get(\"tool_input\"); }\n");
    repository.reports("reads the hook input field 'tool_input'");
}

// req: FR-STR-004 AC 2
#[test]
fn treats_folder_as_an_attribute_key_only_inside_an_attribute() {
    let repository = TestRepository::new();
    repository.write(CORE, "pub fn a(root: &Path) {\n    let folder = root.join(\"x\");\n    let folder = \"notes\";\n}\n");
    repository.omits("embed folder");
    repository.write(
        CORE,
        "#[derive(RustEmbed)]\n#[folder = \"../../resources/\"]\nstruct Assets;\n",
    );
    repository.reports("embeds a file outside the embed folder");
}

// req: FR-TEC-009 AC 1, FR-ARC-002 AC 2
#[test]
fn finds_every_form_of_operating_system_code() {
    for (code, what) in [
        (
            "#[cfg(target_vendor = \"apple\")]\nfn a() {}\n",
            "target_vendor",
        ),
        ("use std::os::macos::fs::MetadataExt;\n", "std::os::macos"),
        ("use std::os::linux::fs::MetadataExt;\n", "std::os::linux"),
        (
            "cfg_select! {\n    unix => { fn a() {} }\n    _ => {}\n}\n",
            "unix",
        ),
        (
            "const OPENER: &str = \"xdg-open\";\nfn a() { std::process::Command::new(OPENER); }\n",
            "xdg-open",
        ),
        (
            "fn a() { std::process::Command::new(\"sh\").arg(\"-c\"); }\n",
            "sh",
        ),
        (
            "pub struct A {\n    #[cfg(test)]\n    x: u8,\n}\nuse std::os::unix::fs::PermissionsExt;\n",
            "std::os::unix",
        ),
    ] {
        let repository = TestRepository::new();
        repository.write(CORE, code);
        repository.reports(&format!(
            "uses '{what}', which depends on the operating system"
        ));
    }
}

// req: FR-TEC-009 AC 1
#[test]
fn skips_test_items_behind_other_attributes() {
    let repository = TestRepository::new();
    repository.write(
        CORE,
        "#[cfg(all(test, unix))]\nmod tests {\n    use std::os::unix::fs::PermissionsExt;\n}\n#[cfg(unix)]\n#[test]\nfn a() {}\n",
    );
    repository.omits("operating system");
}

// req: FR-ARC-002 AC 3
#[test]
fn finds_hook_event_names_and_pointers() {
    for (code, field) in [
        (
            "fn a(e: &str) -> bool { e == \"PreToolUse\" }\n",
            "PreToolUse",
        ),
        (
            "fn a(e: &str) -> bool { e == \"SubagentStop\" }\n",
            "SubagentStop",
        ),
        (
            "fn a(v: &V) { v.pointer(\"/tool_input/file_path\"); }\n",
            "tool_input",
        ),
    ] {
        let repository = TestRepository::new();
        repository.write(CORE, code);
        repository.reports(&format!("reads the hook input field '{field}'"));
    }
    let repository = TestRepository::new();
    repository.write(CORE, "enum Event { SessionStart }\n");
    repository.omits("hook input field");
}

// req: FR-TEC-017 AC 6
#[test]
fn accepts_the_other_constant_forms_of_the_loopback_address() {
    let client = "src/app/cli/loopback_client.rs";
    for code in [
        "fn a(port: u16) { std::net::TcpStream::connect((std::net::Ipv4Addr::LOCALHOST, port)); }\n",
        "const HOST: Ipv4Addr = Ipv4Addr::LOCALHOST;\nfn a(port: u16) {\n    let address = SocketAddr::from((HOST, port));\n    TcpStream::connect_timeout(&address, T);\n}\n",
        "const HOST: &str = \"127.0.0.1:80\";\nfn a() { std::net::TcpStream::connect(HOST); }\n",
    ] {
        let repository = TestRepository::new();
        repository.write(client, code);
        repository.omits("connect");
    }
    let repository = TestRepository::new();
    repository.write(client, "const HOST: &str = \"127.0.0.1.example.com\";\nfn a() { std::net::TcpStream::connect(HOST); }\n");
    repository.reports("does not connect to a constant 127.0.0.1 address");
}

// req: FR-TEC-010 AC 4
#[test]
fn does_not_treat_a_variant_pattern_as_a_call() {
    let repository = TestRepository::new();
    repository.write(
        "src/app/office/controllers/board.rs",
        "use argani_core::Error;\nfn show(r: R) { match r { Err(Error::NotFound(..)) => {} Err(crate::Error::Other(..)) => {} _ => {} } }\n",
    );
    repository.omits("spawn_blocking");
}
