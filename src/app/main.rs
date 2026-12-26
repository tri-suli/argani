//! Entry point of the `argani` binary.

mod app;
mod cli;
mod hook;

use std::process::ExitCode;

fn main() -> ExitCode {
    app::run(std::env::args_os())
}
