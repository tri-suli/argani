#![no_main]

//! `project.json`.

mod common;

use std::path::Path;

use argani_core::home::parse_project;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let home = Path::new("/home/ana/.argani");
    common::repeatable(|| {
        [false, true].map(|check_models| parse_project(data, "web", home, check_models))
    });
});
