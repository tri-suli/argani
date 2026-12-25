//! The `structure` stage: every check of the repository layout and of its sources.
//! It collects all violations before reporting them, ordered by path.

mod ci;
mod docs;
mod interface;
mod language;
mod naming;
mod office;
pub mod reached;
mod release;
pub mod repository;
mod root;
mod rust_rules;
mod source;
#[cfg(test)]
pub mod test_repository;
pub mod tokens;
mod workspace;

use std::path::Path;

pub use repository::Report;
use repository::Repository;
pub use workspace::{SEPARATE_TARGETS, test_target_names};

pub fn check(root: &Path) -> Vec<String> {
    let mut report = Report::default();
    match Repository::open(root) {
        Some(repository) => {
            repository::unreadable(&repository, &mut report);
            root::check(&repository, &mut report);
            naming::check(&repository, &mut report);
            language::check(&repository, &mut report);
            docs::check(&repository, &mut report);
            workspace::check(&repository, &mut report);
            reached::check(&repository, &mut report);
            rust_rules::check(&repository, &mut report);
            interface::check(&repository, &mut report);
            office::check(&repository, &mut report);
            ci::check(&repository, &mut report);
            release::check(&repository, &mut report);
        }
        None => report.add(
            "",
            "structure: cannot list the tracked files; run the check inside a clone of the repository".into(),
        ),
    }
    report.into_lines()
}
