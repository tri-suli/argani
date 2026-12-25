//! Bootstrap of the binary: the only place where subcommands, hook events, and the office router are registered.

use std::ffi::OsString;
use std::process::ExitCode;

use clap::Parser;
use clap::error::ErrorKind;

/// Product version and compilation target, printed by `argani --version`.
const VERSION: &str = concat!(env!("CARGO_PKG_VERSION"), " ", env!("ARGANI_TARGET"));

const EXIT_USAGE: u8 = 2;

#[derive(Parser)]
#[command(name = "argani", version = VERSION, arg_required_else_help = true)]
struct Arguments {}

pub fn run(arguments: impl IntoIterator<Item = OsString>) -> ExitCode {
    match Arguments::try_parse_from(arguments) {
        Ok(Arguments {}) => ExitCode::SUCCESS,
        Err(error)
            if matches!(
                error.kind(),
                ErrorKind::DisplayHelp | ErrorKind::DisplayVersion
            ) =>
        {
            print!("{error}");
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprint!("{error}");
            ExitCode::from(EXIT_USAGE)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_names_the_product_version_and_the_target() {
        let error = Arguments::try_parse_from(["argani", "--version"])
            .err()
            .unwrap();

        assert_eq!(error.kind(), ErrorKind::DisplayVersion);
        assert_eq!(
            error.to_string(),
            format!(
                "argani {} {}\n",
                env!("CARGO_PKG_VERSION"),
                env!("ARGANI_TARGET")
            )
        );
    }
}
