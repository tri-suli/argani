//! Development tasks of the Argani repository, run as `cargo xtask <command>`.

mod benchmark;
mod check;
mod clock;
mod dependencies;
mod end_to_end;
mod fuzzing;
mod nightly;
mod plugin_validation;
mod process;
mod product;
mod rust_tests;
mod sample_projects;
mod stage_model;
mod structure;
mod traceability;

use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask check [--stage <stage>] | requirements-trace | build | release-build | stage-model --human-steps <n> [--conformance-steps <m>] | benchmark [--gate <target>=<first>,<second>...] | nightly [--part <name> [--group <n>/<of>] [--report-failures]]";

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
        ["requirements-trace"] => traceability::command(
            root,
            &traceability::environment,
            tools,
            &mut std::io::stdout(),
        ),
        ["build"] => product::command(root, product::Kind::Local, tools),
        ["release-build"] => product::command(root, product::Kind::Distribution, tools),
        ["stage-model", options @ ..] => {
            stage_model::run(root, options, tools, &mut std::io::stdout())
        }
        ["benchmark"] => benchmark::run(
            root,
            std::env::var("BENCHMARK_RUN").ok().as_deref(),
            tools,
            &mut benchmark::time_process,
            &mut std::io::stdout(),
        ),
        ["benchmark", "--gate", results @ ..] => benchmark::gate(results, &mut std::io::stdout()),
        ["nightly"] => nightly::run(root, None, None, None, tools, &mut std::io::stdout()),
        ["nightly", "--part", part, options @ ..] => {
            let (group, options) = match options {
                ["--group", group, rest @ ..] => (Some(*group), rest),
                rest => (None, rest),
            };
            let log = std::env::var("NIGHTLY_LOG").unwrap_or_else(|_| "not given".into());
            let log = match options {
                [] => Some(None),
                ["--report-failures"] => Some(Some(log.as_str())),
                _ => None,
            };
            if let Some(log) = log {
                nightly::run(root, Some(part), group, log, tools, &mut std::io::stdout())
            } else {
                eprintln!("{USAGE}");
                check::EXIT_CANNOT_RUN
            }
        }
        _ => {
            eprintln!("{USAGE}");
            check::EXIT_CANNOT_RUN
        }
    };
    ExitCode::from(code)
}
