//! Entry point of the `argani` binary.

mod app;
#[cfg_attr(
    not(test),
    expect(dead_code, reason = "no subcommand reports a result yet")
)]
mod cli;
mod hook;

use std::process::ExitCode;

fn main() -> ExitCode {
    app::run(std::env::args_os())
}
