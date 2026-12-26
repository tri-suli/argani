#![no_main]

mod common;

use argani_core::checker::{Artifact, Gate};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let artifact = Artifact::Return {
        gate: Gate::Intent,
        number: 1,
    };
    common::artifact::read(data, &artifact);
});
