#![no_main]

mod common;

use argani_core::checker::Artifact;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let artifact = Artifact::Review {
        round: 1,
        checklist: "code".to_owned(),
    };
    common::artifact::read(data, &artifact);
});
