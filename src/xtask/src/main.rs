//! Development tasks of the Argani repository, run as `cargo xtask <command>`.

mod check;
mod dependencies;
mod end_to_end;
mod plugin_validation;
mod process;
mod product;
mod rust_tests;
mod sample_projects;
mod structure;

use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask check [--stage <stage>] | build | release-build";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let manifest_directory = std::env::var_os("CARGO_MANIFEST_DIR");
    let Some(root) = check::repository_root(manifest_directory.as_deref()) else {
        eprintln!("xtask: CARGO_MANIFEST_DIR is not set; run 'cargo xtask' inside the repository");
        return ExitCode::from(check::EXIT_CANNOT_RUN);
    };
    let tools = &mut process::System;
    let code = match arguments.as_slice() {
        ["check"] => check::run(root, None, tools, &mut std::io::stdout()),
        ["check", "--stage", stage] => check::run(root, Some(stage), tools, &mut std::io::stdout()),
        ["build"] => product::command(root, product::Kind::Local, tools),
        ["release-build"] => product::command(root, product::Kind::Distribution, tools),
        _ => {
            eprintln!("{USAGE}");
            check::EXIT_CANNOT_RUN
        }
    };
    ExitCode::from(code)
}
