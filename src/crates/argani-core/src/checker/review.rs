//! Review files: the verdict line and the findings.

use argani_messages::key;

use super::document::{Document, Line};
use super::violation::Report;

const MOST_NITS: usize = 5;
/// The checklist of the findings that the binary writes from a human note.
const HUMAN: &str = "human";

/// The one of `words` that line 1 starts with.
pub(super) fn word<'a>(document: &Document, words: &[&'a str]) -> Option<&'a str> {
    let first = document.first_line().map_or("", |line| line.text.as_str());
    words.iter().copied().find(|word| {
        first
            .strip_prefix(word)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
    })
}

/// Judges line 1 and returns its verdict word.
pub(super) fn verdict<'a>(
    document: &Document,
    words: &[&'a str],
    report: &mut Report,
) -> Option<&'a str> {
    let found = word(document, words);
    if found.is_none() {
        report
            .add(key::VERDICT_INVALID)
            .line(1)
            .value("words", words.join("|"));
    }
    found
}

/// The parts of `before What: .. Why: .. Fix: ..`, all of them filled.
fn has_parts(text: &str, markers: &[&str]) -> bool {
    let mut rest = text;
    for marker in markers {
        match rest.split_once(marker) {
            Some((before, after)) if !before.trim().is_empty() => rest = after,
            _ => return false,
        }
    }
    !rest.trim().is_empty()
}

/// The severity of a lawful finding.
fn severity(finding: &str, checklist: &str) -> Option<&'static str> {
    let text = finding.strip_prefix("- ")?;
    let (severity, rest) = ["Important", "Nit"].into_iter().find_map(|severity| {
        let rest = text.strip_prefix('[')?.strip_prefix(severity)?;
        Some((severity, rest.strip_prefix("] ")?))
    })?;
    let lawful = if checklist == HUMAN {
        severity == "Important"
            && rest
                .strip_prefix("What: ")
                .is_some_and(|note| !note.trim().is_empty())
    } else {
        has_parts(rest, &[" - What: ", " Why: ", " Fix: "])
    };
    lawful.then_some(severity)
}

fn is_list_item(text: &str) -> bool {
    let number = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let numbered =
        number.len() < text.len() && [". ", ") "].iter().any(|mark| number.starts_with(mark));
    numbered || ["- ", "* ", "+ "].iter().any(|mark| text.starts_with(mark))
}

/// The list items of a review file: each one is a finding.
pub(super) fn items(document: &Document) -> impl Iterator<Item = &Line> {
    document
        .lines
        .iter()
        .filter(|line| !line.code && is_list_item(line.text.trim_start()))
}

pub(super) fn check(document: &Document, checklist: &str, report: &mut Report) {
    let words: &[&str] = if checklist == HUMAN {
        &["CHANGES"]
    } else {
        &["PASS", "CHANGES"]
    };
    verdict(document, words, report);
    let mut nits = 0;
    for line in items(document) {
        // Indented and nested items are judged too; only a `- ` item can be lawful.
        let severity = severity(line.text.trim_start(), checklist);
        nits += usize::from(severity == Some("Nit"));
        if severity.is_none() || severity == Some("Nit") && nits > MOST_NITS {
            report
                .add(key::FINDING_INVALID)
                .line(line.number)
                .value("line", line.number.to_string());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Document, Report, check};

    fn found(content: &str, checklist: &str) -> Vec<(&'static str, Option<usize>)> {
        let mut report = Report::new("review.md".to_owned());
        check(&Document::read(content), checklist, &mut report);
        report
            .found
            .iter()
            .map(|violation| (violation.key.name(), violation.line))
            .collect()
    }

    // req: FR-ART-011 AC 1
    #[test]
    fn wants_the_verdict_word_first() {
        assert_eq!(found("PASS all good\n", "code"), []);
        assert_eq!(found("<!-- note -->\nPASS\n", "code"), []);
        for content in [
            "Result: PASS\n",
            "PASSED\n",
            "\nPASS\n",
            "# Review\nPASS\n",
            "",
        ] {
            assert_eq!(
                found(content, "code"),
                [("verdict-invalid", Some(1))],
                "{content:?}"
            );
        }
    }

    // req: FR-ART-011
    #[test]
    fn allows_five_nits_and_only_whole_findings() {
        let nit = "- [Nit] a b.rs - What: x Why: y Fix: z\n";
        assert_eq!(found(&format!("CHANGES\n{}", nit.repeat(5)), "code"), []);
        assert_eq!(
            found(&format!("CHANGES\n{}", nit.repeat(6)), "code"),
            [("finding-invalid", Some(7))]
        );
        for finding in [
            "- input has no label",
            "* [Nit] a - What: x Why: y Fix: z",
            "- [Nit]a - What: x Why: y Fix: z",
            "- [Important]  - What: x Why: y Fix: z",
            "- [Important] a - What: x Fix: z",
            "- [Important] a - What: x Why: y Fix: ",
        ] {
            let content = format!("CHANGES\n{finding}\n");
            assert_eq!(
                found(&content, "code"),
                [("finding-invalid", Some(2))],
                "{finding}"
            );
        }
    }

    // req: FR-ART-011
    #[test]
    fn reads_the_human_findings_without_a_location() {
        assert_eq!(found("CHANGES\n- [Important] What: warna\n", "human"), []);
        assert_eq!(found("PASS\n", "human"), [("verdict-invalid", Some(1))]);
        for finding in ["- [Nit] What: x", "- [Important] What: ", "- [Important] x"] {
            let content = format!("CHANGES\n{finding}\n");
            assert_eq!(
                found(&content, "human"),
                [("finding-invalid", Some(2))],
                "{finding}"
            );
        }
    }

    #[test]
    fn judges_indented_numbered_and_nested_items() {
        let lawful = "- [Important] a.html:3 - What: x Why: y Fix: z";
        for item in [
            " - [Important] rusak",
            "1. [Important] rusak",
            "2) rusak",
            "  * rusak",
        ] {
            assert_eq!(
                found(&format!("CHANGES\n{item}\n"), "code"),
                [("finding-invalid", Some(2))],
                "{item}"
            );
        }
        assert_eq!(
            found(&format!("CHANGES\n{lawful}\n  - rusak\n"), "code"),
            [("finding-invalid", Some(3))]
        );
        let nits = " - [Nit] a:1 - What: x Why: y Fix: z\n".repeat(6);
        assert_eq!(
            found(&format!("CHANGES\n{nits}"), "code"),
            [("finding-invalid", Some(7))]
        );
    }
}
