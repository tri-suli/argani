#![no_main]

//! `needs-human.md`, which stage derivation reads from the task folder.

mod common;

use argani_core::home::TaskSnapshot;
use argani_core::stage::derive;
use libfuzzer_sys::fuzz_target;

const INTENT: &[u8] = include_bytes!("../../fixtures/intent/valid-contact-page.md");

fuzz_target!(|data: &[u8]| {
    let project = common::project();
    let mut snapshot = TaskSnapshot::default();
    for (name, content) in [
        ("request.md", b"Add a contact page\n".as_slice()),
        ("intent.md", INTENT),
        ("needs-human.md", data),
    ] {
        snapshot
            .files
            .insert(name.to_owned(), Some(content.to_vec()));
    }
    common::repeatable(|| derive(Some(&snapshot), Some(&project)));
});
