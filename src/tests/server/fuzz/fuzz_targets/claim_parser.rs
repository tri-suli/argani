#![no_main]

//! The claim file of a task.

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let home = common::home("claim_parser");
    common::write(&home.claim_file("web", 1), data);
    common::repeatable(|| home.read_claim("web", 1));
});
