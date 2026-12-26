#![no_main]

//! The claim file of a task, and the activity file beside it.

mod common;

use libfuzzer_sys::fuzz_target;

/// A claim of the session that the seed of the activity file names.
const CLAIM: &[u8] = include_bytes!("../../fixtures/claim/valid-running-agent.json");

fuzz_target!(|data: &[u8]| {
    let home = common::home("claim_parser");
    common::write(&home.claim_file("web", 1), data);
    common::repeatable(|| home.read_claim("web", 1));
    common::write(&home.claim_file("web", 2), CLAIM);
    common::write(&home.activity_file("web", 2), data);
    common::repeatable(|| home.read_claim("web", 2));
});
