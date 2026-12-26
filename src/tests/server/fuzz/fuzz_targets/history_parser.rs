#![no_main]

//! `history.jsonl`.

mod common;

use argani_core::home::History;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let folder = common::scratch("history_parser");
    common::write(&folder.join("history.jsonl"), data);
    common::repeatable(|| History::read(folder));
});
