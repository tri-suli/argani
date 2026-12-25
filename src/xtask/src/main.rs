//! Development tasks of the Argani repository, run as `cargo xtask <command>`.

mod check;
mod process;
mod structure;

use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: cargo xtask check [--stage <stage>]";

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let arguments: Vec<&str> = arguments.iter().map(String::as_str).collect();
    let stage = match arguments.as_slice() {
        ["check"] => None,
        ["check", "--stage", stage] => Some(*stage),
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(check::EXIT_CANNOT_RUN);
        }
    };
    // The repository root is two levels above this crate, wherever the command is called from.
    let Some(root) = Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().nth(2) else {
        eprintln!("check: cannot locate the repository root");
        return ExitCode::from(check::EXIT_CANNOT_RUN);
    };
    ExitCode::from(check::run(
        root,
        stage,
        &mut process::System,
        &mut std::io::stdout(),
    ))
}
