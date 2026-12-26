#![no_main]

//! `home.json`.

mod common;

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let home = common::home("home_file_parser");
    common::write(&home.root().join("home.json"), data);
    common::repeatable(|| home.check());
});
