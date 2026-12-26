#![no_main]

mod common;

use argani_core::checker::Artifact;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| common::artifact::read(data, &Artifact::Acceptance { round: 1 }));
