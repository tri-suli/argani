#![no_main]

//! `snapshot.json` of a project and `manifest.json` of its snapshot.

mod common;

use argani_core::snapshot::{Marker, verify};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let folder = common::scratch("snapshot_parser");
    common::write(&folder.join("snapshot.json"), data);
    common::write(&folder.join("manifest.json"), data);
    common::repeatable(|| (Marker::read(folder), verify(folder)));
});
