//! The rules that artifacts share: title, head lines, sections, closing line, and placeholders.

use argani_messages::key;

use super::document::Document;
use super::template::placeholders;
use super::violation::Report;
use super::{Artifact, template};

/// The fixed parts of one kind of artifact.
#[derive(Default)]
pub(super) struct Shape {
    /// The word of `# <title>: ...`; a verdict file has none.
    pub(super) title: Option<&'static str>,
    pub(super) closing: &'static str,
    /// Whether the head needs one `Date:` line.
    pub(super) dated: bool,
    pub(super) required: &'static [&'static str],
    pub(super) forbidden: &'static [&'static str],
    /// Whether template placeholders are reported.
    pub(super) placeholders: bool,
}

impl Shape {
    pub(super) fn check(&self, artifact: &Artifact, document: &Document, report: &mut Report) {
        if let Some(kind) = self.title {
            title(kind, document, report);
        }
        if document
            .last_line()
            .is_none_or(|line| line.code || line.text.trim_end() != self.closing)
        {
            report
                .add(key::CLOSING_LINE_MISSING)
                .value("closing", self.closing);
        }
        if self.dated {
            let dates = document.head_values("Date");
            if !matches!(dates.as_slice(), [(_, value)] if is_date(value)) {
                report
                    .add(key::DATE_INVALID)
                    .line(dates.last().map(|(line, _)| *line));
            }
        }
        for name in self.required {
            if !document.has_section(name) {
                report.add(key::SECTION_MISSING).value("section", *name);
            }
        }
        for (line, name, _) in document.sections() {
            if self.forbidden.contains(&name) {
                report
                    .add(key::SECTION_FORBIDDEN)
                    .line(line.number)
                    .value("section", name);
            }
        }
        if self.placeholders {
            let tokens = placeholders(template(artifact));
            // A claim is copied from the intent and must not change, so it may hold anything.
            let written = document.lines.iter().filter(|line| {
                !line.code
                    && line.prose.contains('<')
                    && !line.text.starts_with("Claim:")
                    && !line
                        .section_name()
                        .is_some_and(|name| name.starts_with("AC-"))
            });
            for line in written {
                for token in tokens.iter().filter(|token| line.prose.contains(**token)) {
                    report
                        .add(key::PLACEHOLDER_LEFT)
                        .line(line.number)
                        .value("token", *token);
                }
            }
        }
    }
}

fn title(kind: &str, document: &Document, report: &mut Report) {
    let first = document.lines.iter().find(|line| !line.blank());
    let found = first
        .and_then(|line| {
            line.text
                .strip_prefix("# ")?
                .strip_prefix(kind)?
                .strip_prefix(": ")
        })
        .is_some_and(|title| !title.trim().is_empty());
    if !found {
        report
            .add(key::TITLE_INVALID)
            .value("kind", kind)
            .line(first.map(|line| line.number));
    }
}

/// A calendar date written `YYYY-MM-DD`.
pub(super) fn is_date(value: &str) -> bool {
    let number = |range| {
        value
            .get(range)
            .filter(|digits: &&str| digits.bytes().all(|byte| byte.is_ascii_digit()))
            .and_then(|digits| digits.parse::<i16>().ok())
    };
    let separated =
        value.len() == 10 && value.get(4..5) == Some("-") && value.get(7..8) == Some("-");
    match (number(0..4), number(5..7), number(8..10)) {
        (Some(year @ 1..), Some(month), Some(day)) if separated => i8::try_from(month)
            .ok()
            .zip(i8::try_from(day).ok())
            .is_some_and(|(month, day)| jiff::civil::Date::new(year, month, day).is_ok()),
        _ => false,
    }
}

/// Words that stand where content is still missing.
const FILLERS: [&str; 8] = ["tbd", "todo", "n/a", "none", "?", "-", "...", "…"];

/// Whether a required value holds nothing: empty, a filler word, or an empty code span.
pub(super) fn is_filler(value: &str) -> bool {
    let value = value.trim().trim_matches('`').trim().to_lowercase();
    value.is_empty() || FILLERS.contains(&value.as_str())
}

/// The list item that `text` is, without its `- ` marker.
pub(super) fn item(text: &str) -> Option<&str> {
    Some(text.trim().strip_prefix("- ")?.trim())
}

#[cfg(test)]
mod tests {
    use super::{is_date, is_filler};

    #[test]
    fn accepts_only_calendar_dates_in_one_form() {
        assert!(is_date("2028-02-29") && is_date("2026-12-31"));
        for value in [
            "2026-02-29",
            "2026-13-01",
            "2026-1-01",
            "26-01-01",
            "2026/01/01",
            "2026-01/01",
            "2026-01-011",
            "2026-+1-01",
            "2026-01-€",
            "",
        ] {
            assert!(!is_date(value), "{value}");
        }
    }

    #[test]
    fn knows_the_fillers_in_any_case() {
        for value in [
            "", " tbd ", "ToDo", "N/A", "None", "?", "-", "...", "…", "``", "` `",
        ] {
            assert!(is_filler(value), "{value:?}");
        }
        assert!(!is_filler("`npm test`") && !is_filler("not applicable to guests"));
    }
}
