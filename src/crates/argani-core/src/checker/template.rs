//! The artifact templates that the binary carries. A placeholder is a `<...>` of its template.

use super::{Artifact, Gate};

/// The template of `artifact`.
pub fn template(artifact: &Artifact) -> &'static str {
    match artifact {
        Artifact::Intent => include_str!("../../resources/templates/intent.md"),
        Artifact::Spec => include_str!("../../resources/templates/spec.md"),
        Artifact::Verification => include_str!("../../resources/templates/verification.md"),
        Artifact::Plan => include_str!("../../resources/templates/plan.md"),
        Artifact::Build => include_str!("../../resources/templates/build.md"),
        Artifact::Decision => include_str!("../../resources/templates/decision.md"),
        Artifact::Review { .. } => include_str!("../../resources/templates/review.md"),
        Artifact::Acceptance { .. } => include_str!("../../resources/templates/acceptance.md"),
        Artifact::SpecCheck { .. } => include_str!("../../resources/templates/spec-check.md"),
        Artifact::Return {
            gate: Gate::Intent, ..
        } => include_str!("../../resources/templates/intent-return.md"),
        Artifact::Return {
            gate: Gate::Spec, ..
        } => include_str!("../../resources/templates/spec-return.md"),
    }
}

/// Every distinct `<...>` of a template.
pub(super) fn placeholders(template: &str) -> Vec<&str> {
    let mut found: Vec<&str> = template
        .match_indices('<')
        .filter_map(|(start, _)| {
            let rest = &template[start..];
            let end = rest[1..].find(['<', '>', '\n'])? + 2;
            (rest[..end].ends_with('>')).then(|| &rest[..end])
        })
        .collect();
    found.sort_unstable();
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::placeholders;

    #[test]
    fn takes_only_closed_angle_brackets_on_one_line() {
        assert_eq!(placeholders("<b> <a> <b> < c\n> <d"), ["<a>", "<b>"]);
    }
}
