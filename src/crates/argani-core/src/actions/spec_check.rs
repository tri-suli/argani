//! The copies that a spec check compares with (FR-ART-018, step 3 of the sync action). They have
//! to be there before `spec-writer` runs, or a half finished spec could be approved.

use crate::stage::Stage;

use super::framework::{Current, Write};

/// The copies of `spec.md` and `verification.md` of the round of a spec check, each only when
/// there is none yet. Nothing at any other stage.
pub(super) fn copies(current: &Current) -> Vec<Write> {
    let Stage::NeedsSpecCheck { round, .. } = current.stage else {
        return Vec::new();
    };
    let files = &current.snapshot.files;
    let sources = [
        ("spec.md", "spec-before.md"),
        ("verification.md", "verification-before.md"),
    ];
    sources
        .into_iter()
        .filter_map(|(source, copy)| {
            let name = format!("review/round-{round}/{copy}");
            let content = files.get(source).cloned().flatten()?;
            (!files.contains_key(&name)).then_some(Write::File { name, content })
        })
        .collect()
}

#[cfg(test)]
mod tests;
