#![no_main]

//! One day of the event log.

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let home = common::home("event_log_parser");
    common::write(&home.root().join("events/2026-03-01.jsonl"), data);
    common::repeatable(|| home.read_events("2026-03-01"));
});
