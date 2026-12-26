#![no_main]

//! `ledger.jsonl`.

mod common;

use argani_core::ledger;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let home = common::home("ledger_parser");
    common::write(&home.ledger_file(), data);
    common::repeatable(|| ledger::read(&home));
});
