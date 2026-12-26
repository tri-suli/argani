#![no_main]

//! The text of `task command` that a skill hands over on standard input with `--from-skill`.

mod common;

use libfuzzer_sys::fuzz_target;

/// The binary crate has no library, so its grammar is compiled into this target.
#[allow(dead_code)]
#[path = "../../../../app/cli/grammar.rs"]
mod grammar;

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    common::repeatable(|| {
        let command = grammar::command(text);
        let link = command.as_ref().and_then(|found| grammar::link(found.rest));
        format!("{command:?} {link:?}")
    });
});
