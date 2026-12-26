//! `returns/<gate>-<n>.md`: a downstream Agent sends a document back.

use argani_messages::key;

use super::artifact::round_file;
use super::document::{Document, Line};
use super::shape::{is_filler, item};
use super::violation::Report;
use super::{Context, Gate};

const SECTION: &str = "Problems";
const MOST_PROBLEMS: usize = 10;

/// `- <file> <section> - Problem: .. Why: ..`
fn is_problem(text: &str) -> bool {
    item(text)
        .and_then(|item| item.split_once(" - Problem: "))
        .and_then(|(place, rest)| {
            let (problem, why) = rest.split_once(" Why: ")?;
            Some(
                place.split_whitespace().nth(1).is_some() && !is_filler(problem) && !is_filler(why),
            )
        })
        .unwrap_or_default()
}

/// The first part of the return file that is wrong.
fn problem(gate: Gate, number: u32, document: &Document, context: &Context<'_>) -> Option<String> {
    let written = document.head_values("Return");
    if !matches!(written.as_slice(), [(_, value)] if *value == number.to_string()) {
        return Some("Return:".to_owned());
    }
    let missing = (1..number)
        .map(|earlier| format!("returns/{}-{earlier}.md", gate.name()))
        .find(|path| !context.task_files.contains(&path.as_str()));
    if missing.is_some() || !document.has_section(SECTION) {
        return missing;
    }
    let lines: Vec<&Line> = document
        .section(SECTION)
        .into_iter()
        .filter(|line| !line.blank())
        .collect();
    let whole = !lines.is_empty()
        && lines
            .iter()
            .all(|line| !line.code && is_problem(&line.text));
    (!whole || lines.len() > MOST_PROBLEMS).then(|| format!("## {SECTION}"))
}

/// The downstream document whose existence closes the gate.
fn downstream<'a>(gate: Gate, files: &[&'a str]) -> Option<&'a str> {
    files.iter().copied().find(|path| match gate {
        Gate::Intent => matches!(*path, "spec.md" | "verification.md"),
        Gate::Spec => *path == "plan.md" || round_file(path).is_some(),
    })
}

pub(super) fn check(
    gate: Gate,
    number: u32,
    document: &Document,
    context: &Context<'_>,
    report: &mut Report,
) {
    if let Some(problem) = problem(gate, number, document, context) {
        let written = document.head_values("Return");
        report
            .add(key::RETURN_INVALID)
            .line(written.last().map(|(line, _)| *line))
            .value("number", number.to_string())
            .value("problem", problem);
    }
    if let Some(document) = downstream(gate, context.task_files) {
        report
            .add(key::RETURN_NOT_ALLOWED)
            .value("document", document);
    }
}

#[cfg(test)]
mod tests {
    use super::{Context, Document, Gate, Report, check};

    const PROBLEM: &str = "- spec.md Approach - Problem: vague Why: cannot plan";

    fn found(gate: Gate, number: u32, content: &str, files: &[&str]) -> Vec<&'static str> {
        let context = Context {
            task_files: files,
            ..Context::EMPTY
        };
        let mut report = Report::new("returns/spec-2.md".to_owned());
        check(
            gate,
            number,
            &Document::read(content),
            &context,
            &mut report,
        );
        report
            .found
            .iter()
            .map(|violation| violation.key.name())
            .collect()
    }

    // req: FR-ART-030 AC 2
    #[test]
    fn wants_its_number_the_earlier_files_and_one_to_ten_whole_problems() {
        let second = |body: &str| format!("Return: 2\n## Problems\n{body}\n");
        let earlier = ["returns/spec-1.md"];
        let lawful = second(&[PROBLEM; 10].join("\n"));
        assert_eq!(found(Gate::Spec, 2, &lawful, &earlier), [""; 0]);
        assert_eq!(
            found(Gate::Spec, 2, &second(PROBLEM), &["returns/intent-1.md"]),
            ["return-invalid"]
        );
        for content in [
            second(&[PROBLEM; 11].join("\n")),
            second(""),
            second("- None"),
            second("plain"),
            second("- spec.md - Problem: a Why: b"),
            second("- spec.md Approach - Problem: TBD Why: b"),
            second("- spec.md Approach - Problem: a"),
            second(&format!("```\n{PROBLEM}\n```")),
            format!("Return: 1\n## Problems\n{PROBLEM}\n"),
            format!("## Problems\n{PROBLEM}\n"),
        ] {
            assert_eq!(
                found(Gate::Spec, 2, &content, &earlier),
                ["return-invalid"],
                "{content}"
            );
        }
        // A missing section has a rule of its own.
        assert_eq!(found(Gate::Spec, 2, "Return: 2\n", &earlier), [""; 0]);
    }

    // req: FR-ART-030 AC 2
    #[test]
    fn closes_the_gate_once_the_downstream_document_exists() {
        let content = format!("Return: 1\n## Problems\n{PROBLEM}\n");
        for (gate, file) in [
            (Gate::Intent, "spec.md"),
            (Gate::Intent, "verification.md"),
            (Gate::Spec, "plan.md"),
            (Gate::Spec, "review/round-1/change.diff"),
        ] {
            assert_eq!(
                found(gate, 1, &content, &[file]),
                ["return-not-allowed"],
                "{file}"
            );
        }
        assert_eq!(
            found(Gate::Spec, 1, &content, &["spec.md", "build.md"]),
            [""; 0]
        );
    }
}
