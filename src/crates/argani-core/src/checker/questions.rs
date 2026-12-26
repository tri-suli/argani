//! `## Questions for human`: `None`, or one to three question blocks.

use argani_messages::key;

use super::document::{Document, Line, field};
use super::violation::Report;

const SECTION: &str = "Questions for human";

/// Checks the section when it exists and returns the number of question blocks.
pub(super) fn check(document: &Document, report: &mut Report) -> usize {
    if !document.has_section(SECTION) {
        return 0;
    }
    let lines: Vec<&Line> = document
        .section(SECTION)
        .into_iter()
        .filter(|line| !line.code && !line.blank())
        .collect();
    if matches!(lines.as_slice(), [only] if matches!(only.text.trim(), "None" | "- None")) {
        return 0;
    }
    let starts: Vec<usize> = (0..lines.len())
        .filter(|index| field(&lines[*index].text, "Question").is_some())
        .collect();
    // Text outside every block, or a section that says nothing at all.
    if starts.first() != Some(&0) {
        report.add(key::QUESTION_INVALID).value("question", "1");
    }
    if starts.len() > 3 {
        report
            .add(key::QUESTION_COUNT_INVALID)
            .value("count", starts.len().to_string());
    }
    let ends = starts.iter().copied().skip(1).chain([lines.len()]);
    for (number, (start, end)) in starts.iter().copied().zip(ends).enumerate() {
        block(number + 1, &lines[start..end], report);
    }
    starts.len()
}

#[derive(Default)]
struct Block<'a> {
    question: String,
    contexts: usize,
    context: String,
    sentences: Vec<&'a str>,
    choices: Vec<&'a str>,
    options: usize,
    broken_options: bool,
}

/// `n. text` as its number and text.
pub(super) fn numbered(text: &str) -> Option<(&str, &str)> {
    let (number, rest) = text.trim().split_once('.')?;
    let digits = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    let rest = rest
        .strip_prefix(' ')
        .or_else(|| rest.is_empty().then_some(rest))?;
    digits.then(|| (number, rest.trim()))
}

fn block(number: usize, lines: &[&Line], report: &mut Report) {
    let mut block = Block::default();
    for line in lines {
        if let Some(value) = field(&line.text, "Question") {
            block.question.push_str(value);
        } else if let Some(value) = field(&line.text, "Context") {
            block.contexts += 1;
            block.context.push_str(value);
            block.sentences.extend(field(&line.prose, "Context"));
        } else if let Some(value) = field(&line.text, "Choice") {
            block.choices.push(value);
        } else if let Some((written, option)) = numbered(&line.text) {
            block.options += 1;
            block.broken_options |= block.choices.is_empty()
                || option.is_empty()
                || written != block.options.to_string();
        } else if !block.choices.is_empty() {
            block.broken_options = true;
        } else if block.contexts > 0 {
            block.context.push_str(&line.text);
            block.sentences.push(&line.prose);
        } else {
            block.question.push_str(&line.text);
        }
    }
    let first = lines.first().map_or(0, |line| line.number);
    let number = number.to_string();
    if block.question.trim().is_empty()
        || block.contexts != 1
        || block.context.trim().is_empty()
        || sentences(&block.sentences) > 3
    {
        report
            .add(key::QUESTION_INVALID)
            .line(first)
            .value("question", number);
    }
    let lawful_choice = match block.choices.as_slice() {
        [] => block.options == 0,
        ["single" | "multiple"] => (2..=9).contains(&block.options) && !block.broken_options,
        _ => false,
    };
    if !lawful_choice {
        report
            .add(key::QUESTION_CHOICE_INVALID)
            .line(first)
            .value("problem", format!("Choice: {}", block.choices.join(", ")));
    }
}

/// shortcut: a sentence ends at a word that ends in `.`, `!`, `?` or `…`, so an abbreviation such as
/// "e.g." counts as an end; refine when a lawful context is rejected for it.
fn sentences(parts: &[&str]) -> usize {
    let mut ended = 0;
    let mut open = false;
    for word in parts.iter().flat_map(|part| part.split_whitespace()) {
        let ends = word
            .trim_end_matches(['"', '\'', ')', '*', '_'])
            .ends_with(['.', '!', '?', '…']);
        ended += usize::from(ends);
        open = !ends;
    }
    ended + usize::from(open)
}

#[cfg(test)]
mod tests {
    use super::{Document, Report, check, sentences};

    fn found(body: &str) -> Vec<&'static str> {
        let document = Document::read(&format!("## Questions for human\n{body}\n"));
        let mut report = Report::new("intent.md".to_owned());
        check(&document, &mut report);
        report
            .found
            .iter()
            .map(|violation| violation.key.name())
            .collect()
    }

    // req: FR-ART-015
    #[test]
    fn wants_none_or_whole_blocks() {
        let question = "Question: a?\nContext: b.";
        for body in ["None", "- None", question] {
            assert_eq!(found(body), [""; 0], "{body}");
        }
        for body in [
            "",
            "```\nNone\n```",
            "No questions",
            "Intro\nQuestion: a?\nContext: b.",
            "Question:\nContext: b.",
            "Question: a?\nContext:",
            "Question: a?\nContext: b.\nContext: c.",
            "Question: a?\nContext: One. Two. Three. Four",
        ] {
            assert_eq!(found(body), ["question-invalid"], "{body}");
        }
        assert_eq!(
            found("Question: a?\nmore\nContext: One. Two.\n`Three`."),
            [""; 0]
        );
    }

    // req: FR-ART-015
    #[test]
    fn wants_two_to_nine_numbered_options_of_a_choice() {
        let block = "Question: a?\nContext: b.\n";
        let options =
            |count: usize| -> String { (1..=count).map(|n| format!("{n}. x\n")).collect() };
        for count in [2, 9] {
            let body = format!("{block}Choice: multiple\n{}", options(count));
            assert_eq!(found(&body), [""; 0], "{body}");
        }
        for tail in [
            format!("Choice: single\n{}", options(1)),
            format!("Choice: single\n{}", options(10)),
            "Choice: single\n1. x\n3. y".to_owned(),
            "Choice: single\n1. x\n2.".to_owned(),
            "Choice: single\n1. x\n2.y".to_owned(),
            "Choice: single\n1. x\nplain\n2. y".to_owned(),
            "Choice: single\nChoice: single\n1. x\n2. y".to_owned(),
            options(2),
        ] {
            let body = format!("{block}{tail}");
            assert_eq!(found(&body), ["question-choice-invalid"], "{body}");
        }
    }

    #[test]
    fn counts_sentences_by_their_end_marks() {
        assert_eq!(sentences(&[]), 0);
        assert_eq!(sentences(&["README.md (lihat.) dan", "lagi! Ya? tentu"]), 4);
    }
}
