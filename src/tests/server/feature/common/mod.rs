//! Test helpers shared by the flow tests. Not a test target.
#![allow(dead_code, reason = "every test target uses only a part")]

pub mod directory;
pub mod fake_agent;
pub mod process;
pub mod recorder;
pub mod sample_project;

/// The root of the repository.
pub fn repository() -> &'static std::path::Path {
    std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
}
