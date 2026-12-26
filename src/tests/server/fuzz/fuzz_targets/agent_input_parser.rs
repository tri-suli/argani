#![no_main]

//! The JSON input of an Agent, read as each subcommand that takes one reads it.

mod common;

use libfuzzer_sys::fuzz_target;

/// The binary crate has no library, so its readers are compiled into this target.
#[allow(dead_code)]
#[path = "../../../../app/cli/agent_input.rs"]
mod agent_input;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    common::repeatable(|| {
        let split = agent_input::split(text);
        let limit = agent_input::time_limit(text);
        let link = agent_input::link(text);
        format!("{split:?} {limit:?} {link:?}")
    });
});
