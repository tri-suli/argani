use super::super::test_repository::{EVENT_CALLS, TestRepository};

const DEFINITION: &str = r#"
#[derive(Parser)]
struct Arguments { #[command(subcommand)] command: Command }
#[derive(Subcommand)]
enum Command {
    Board,
    #[command(subcommand)]
    Factory(FactoryAction),
    Office { #[command(subcommand)] action: Option<OfficeAction> },
    #[command(subcommand)]
    Hook(HookEvent),
}
#[derive(Subcommand)]
enum FactoryAction { Start { dir: Option<String> }, ReportHandoverStep }
#[derive(Subcommand)]
enum OfficeAction { Stop, Serve }
#[derive(Subcommand)]
enum HookEvent { BeforeWrite }
"#;
const FILES: [&str; 6] = [
    "board",
    "factory/start",
    "factory/report_handover_step",
    "office/launch",
    "office/stop",
    "office/serve",
];

// req: FR-TEC-024 AC 1, FR-STR-009 AC 14
#[test]
fn matches_command_files_with_the_clap_definition() {
    let repository = TestRepository::new();
    repository.write("src/app/cli/arguments.rs", DEFINITION);
    repository.reports("layout: subcommand 'factory report-handover-step' has no file; add 'src/app/cli/commands/factory/report_handover_step.rs'");
    repository.reports(
        "layout: subcommand 'office' has no file; add 'src/app/cli/commands/office/launch.rs'",
    );
    for file in FILES {
        repository.write(&format!("src/app/cli/commands/{file}.rs"), "");
    }
    repository.omits("has no file");
    repository.omits("has no matching subcommand");
    repository.write("src/app/cli/commands/extra.rs", "");
    repository.reports("layout: 'src/app/cli/commands/extra.rs' has no matching subcommand");
}

// req: FR-TEC-024 AC 2
#[test]
fn requires_one_registration_of_every_command_and_event() {
    let repository = TestRepository::new();
    repository.write("src/app/cli/commands/board.rs", "");
    repository.write("src/app/cli/commands/factory/start.rs", "");
    repository.write("src/app/hook/events/before_write.rs", "");
    repository.write(
        "src/app/app.rs",
        &format!("use crate::cli::commands::{{self, factory}};\nfn run() {{ commands::board::run(); factory::start::run(); {EVENT_CALLS} }}\n"),
    );
    repository.omits("not registered");
    repository.write(
        "src/app/app.rs",
        "fn run() { commands::board::run(); commands::board::run(); }\n",
    );
    repository.reports("layout: 'src/app/cli/commands/board.rs' is not registered exactly once");
    repository
        .reports("layout: 'src/app/hook/events/before_write.rs' is not registered exactly once");
}

// req: FR-TEC-024 AC 3
#[test]
fn requires_controllers_and_middleware_in_the_routes() {
    let repository = TestRepository::new();
    repository.write("src/app/office/controllers/board.rs", "");
    repository.write("src/app/office/middleware/host_rule.rs", "");
    repository.write(
        "src/app/office/routes.rs",
        "use super::controllers::board;\nuse super::middleware;\nfn routes() { Router::new().route(board::show).layer(middleware::host_rule::check); }\n",
    );
    repository.omits("layout:");
    repository.write(
        "src/app/office/server.rs",
        "fn a() { axum::Router::new(); }\n",
    );
    repository.write("src/app/office/routes.rs", "");
    repository.reports("'src/app/office/controllers/board.rs' is not referenced exactly once");
    repository.reports("'src/app/office/middleware/host_rule.rs' is not referenced exactly once");
    repository.reports("layout: 'src/app/office/server.rs:1' creates a Router outside");
}

// req: FR-TEC-024 AC 4
#[test]
fn keeps_file_access_out_of_the_interface_files() {
    let repository = TestRepository::new();
    repository.write("src/app/cli/commands/board.rs", "use std::{fs, io};\n");
    repository.write(
        "src/app/hook/events/before_write.rs",
        "fn handle() { rusqlite::Connection::open(); }\n",
    );
    repository.reports("layout: 'src/app/cli/commands/board.rs:1' uses 'std::fs'");
    repository.reports("layout: 'src/app/hook/events/before_write.rs:1' uses 'rusqlite'");
}
