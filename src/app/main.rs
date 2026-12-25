//! Entry point of the `argani` binary.

mod app;

use std::process::ExitCode;

fn main() -> ExitCode {
    app::run(std::env::args_os())
}
