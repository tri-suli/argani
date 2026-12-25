//! Passes the compilation target to the crate, because Cargo exposes it only to build scripts.

use std::env;

fn main() -> Result<(), env::VarError> {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-env=ARGANI_TARGET={}", env::var("TARGET")?);
    Ok(())
}
