//! Development tasks of the Argani repository, run as `cargo xtask <command>`.

use std::process::ExitCode;

const EXIT_CANNOT_RUN: u8 = 2;

fn main() -> ExitCode {
    eprintln!("usage: cargo xtask <command>");
    ExitCode::from(EXIT_CANNOT_RUN)
}
