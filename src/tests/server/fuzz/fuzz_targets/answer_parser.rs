#![no_main]

//! The answer that the human gives to Needs human, `Qn:` included, for every reason of an entry.

mod common;

use libfuzzer_sys::fuzz_target;

/// The binary crate has no library, so its grammar is compiled into this target.
#[allow(dead_code)]
#[path = "../../../../app/cli/grammar.rs"]
mod grammar;

const REASONS: [&str; 4] = [
    "agent-question",
    "review-rounds-used-up",
    "human-action-needed",
    "handover-uncertain",
];

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    for reason in REASONS {
        common::repeatable(|| {
            let (visit, body) = grammar::visit(text);
            let reply = grammar::reply(reason, &[Some(false), Some(true), None], body);
            format!("{visit:?} {reply:?}")
        });
    }
});
