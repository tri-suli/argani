//! Fails the build on an inconsistent catalog and generates the key and cause constants.

use std::path::PathBuf;
use std::process::ExitCode;
use std::{env, fs};

#[path = "src/check.rs"]
mod check;
#[path = "src/kind.rs"]
mod kind;
#[path = "src/template.rs"]
mod template;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("{message}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), String> {
    for path in [
        "build.rs",
        "resources/messages",
        "src/check.rs",
        "src/kind.rs",
        "src/template.rs",
    ] {
        println!("cargo::rerun-if-changed={path}");
    }
    let read = |path: &str| fs::read_to_string(path).map_err(|error| format!("{path}: {error}"));
    let names = check::check(
        &read("resources/messages/en.json")?,
        &read("resources/messages/id.json")?,
    )?;
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("OUT_DIR is not set")?);
    for (file, code) in [
        ("keys.rs", check::constants("Key", &names.keys)),
        ("causes.rs", check::constants("Cause", &names.causes)),
    ] {
        fs::write(out.join(file), code).map_err(|error| format!("{file}: {error}"))?;
    }
    Ok(())
}
