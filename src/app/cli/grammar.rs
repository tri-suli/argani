//! The text of the human: the arguments of `task command` (PRD-02 10.1.1) and the answer to Needs
//! human (PRD-04 10.7.3). Pure functions; the fuzz targets compile this file.

use argani_core::actions::{QuestionReply, Reply};
use argani_core::home::{LinkKind, TaskCode};

/// The first words of `task command`.
const ACTIONS: [&str; 6] = ["answer", "cancel", "revise", "rework", "rate", "link"];

#[derive(Debug, PartialEq, Eq)]
pub struct Text<'a> {
    pub action: &'a str,
    pub task: &'a str,
    /// Of `in <dir>`, which follows only a slug.
    pub directory: Option<&'a str>,
    /// What is left, as it was written.
    pub rest: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Link<'a> {
    Add(&'a str, LinkKind),
    Retype(LinkKind),
    Remove(&'a str),
}

/// The first word of `text` and what follows it.
fn word(text: &str) -> (&str, &str) {
    let text = text.trim_start();
    let end = text.find(char::is_whitespace).unwrap_or(text.len());
    (&text[..end], text[end..].trim_start())
}

pub fn command(text: &str) -> Option<Text<'_>> {
    let (action, rest) = word(text);
    let (task, mut rest) = word(rest);
    if !ACTIONS.contains(&action) || task.is_empty() {
        return None;
    }
    let mut directory = None;
    if TaskCode::parse(task).is_none() && word(rest).0 == "in" {
        let (named, after) = word(word(rest).1);
        let named = named
            .strip_suffix([',', '.'])
            .filter(|name| !name.is_empty());
        directory = Some(named.unwrap_or(word(word(rest).1).0));
        rest = after;
        if directory == Some("") {
            return None;
        }
    }
    Some(Text {
        action,
        task,
        directory,
        rest: rest.trim_end(),
    })
}

fn kind(word: &str) -> Option<LinkKind> {
    match word {
        "fix" => Some(LinkKind::Fix),
        "follow-up" => Some(LinkKind::FollowUp),
        _ => None,
    }
}

/// The three forms of `link`.
pub fn link(rest: &str) -> Option<Link<'_>> {
    let words: Vec<&str> = rest.split_whitespace().collect();
    match words[..] {
        ["--to", origin, "--type", wanted] => Some(Link::Add(origin, kind(wanted)?)),
        ["--type", wanted] => kind(wanted).map(Link::Retype),
        ["--remove", origin] => Some(Link::Remove(origin)),
        _ => None,
    }
}

/// `V<n>`, when the answer starts with it, and the answer itself.
pub fn visit(rest: &str) -> (Option<u32>, &str) {
    let (first, after) = word(rest);
    let number = first.strip_prefix('V').and_then(positive);
    match number {
        Some(number) => (Some(number), after.trim_end()),
        None => (None, rest.trim()),
    }
}

fn positive(text: &str) -> Option<u32> {
    let digits = text.bytes().all(|byte| byte.is_ascii_digit());
    digits.then(|| text.parse().ok()).flatten()
}

fn quoted(text: &str) -> Option<&str> {
    text.strip_prefix('"')?.strip_suffix('"')
}

fn unquoted(text: &str) -> &str {
    quoted(text).unwrap_or(text)
}

/// Where each `Q<n>:` outside quotes starts and ends.
fn markers(body: &str) -> Vec<(usize, usize, u32)> {
    let mut found = Vec::new();
    let mut inside = false;
    let mut before = ' ';
    for (at, c) in body.char_indices() {
        if c == '"' {
            inside = !inside;
        } else if !inside
            && c == 'Q'
            && before.is_whitespace()
            && let Some((digits, _)) = body[at + 1..].split_once(':')
            && let Some(number) = positive(digits)
        {
            found.push((at, at + digits.len() + 2, number));
        }
        before = c;
    }
    found
}

/// One answer of one question; `None` when it has spaces that need quotes.
fn question(text: &str, offers_choices: bool, marked: bool) -> Option<QuestionReply> {
    if offers_choices {
        let (first, after) = word(text);
        if first == "other"
            && let Some(other) = quoted(after)
        {
            return Some(QuestionReply::Other(other.to_owned()));
        }
        let numbers: Option<Vec<u32>> = text.split(',').map(positive).collect();
        if let Some(numbers) = numbers {
            return Some(QuestionReply::Choices(numbers));
        }
    }
    if let Some(inside) = quoted(text) {
        return Some(QuestionReply::Text(inside.to_owned()));
    }
    let needs_quotes = marked && text.contains(char::is_whitespace);
    (!needs_quotes).then(|| QuestionReply::Text(text.to_owned()))
}

/// The replies to the questions of an `agent-question` entry. `Err` is the question at fault.
fn questions(body: &str, choices: &[bool]) -> Result<Reply, u32> {
    let offers = |number: u32| {
        let index = usize::try_from(number).ok().and_then(|n| n.checked_sub(1));
        index.and_then(|index| choices.get(index)) == Some(&true)
    };
    let found = markers(body);
    if found.is_empty() {
        if choices.len() != 1 {
            return Err(1);
        }
        let reply = question(body, offers(1), false).ok_or(1_u32)?;
        return Ok(Reply::Questions(vec![(1, reply)]));
    }
    if found[0].0 != 0 {
        return Err(1);
    }
    let ends = found.iter().skip(1).map(|next| next.0).chain([body.len()]);
    found
        .iter()
        .zip(ends)
        .map(|(&(_, start, number), end)| {
            let reply = question(body[start..end].trim(), offers(number), true);
            Ok((number, reply.ok_or(number)?))
        })
        .collect::<Result<_, _>>()
        .map(Reply::Questions)
}

/// `AC-<n> PASS|FAIL ... ["<note>"]`.
fn results(body: &str) -> Result<Reply, u32> {
    let mut results = Vec::new();
    let mut rest = body;
    while let (criterion, after) = word(rest)
        && let Some(number) = criterion.strip_prefix("AC-").and_then(positive)
    {
        let (result, after) = word(after);
        let passed = match result {
            "PASS" => true,
            "FAIL" => false,
            _ => return Err(number),
        };
        results.push((number, passed));
        rest = after;
    }
    let note = match rest.trim() {
        "" => None,
        note => Some(quoted(note).ok_or(1_u32)?.to_owned()),
    };
    if results.is_empty() {
        return Err(1);
    }
    Ok(Reply::Results { results, note })
}

/// `DONE [<link>] ["<note>"]`.
fn done(rest: &str) -> Result<Reply, u32> {
    let (link, note) = if rest.starts_with('"') {
        ("", rest)
    } else {
        word(rest)
    };
    let note = match note {
        "" => None,
        note => Some(quoted(note).ok_or(1_u32)?.to_owned()),
    };
    Ok(Reply::Done {
        link: (!link.is_empty()).then(|| link.to_owned()),
        note,
    })
}

/// What `body` says to an entry of `reason` whose questions offer `choices`. `Err` is the question
/// at fault. A word that the reason does not take is left for the action to refuse.
pub fn reply(reason: &str, choices: &[bool], body: &str) -> Result<Reply, u32> {
    let body = body.trim();
    if body == "CANCEL" {
        return Ok(Reply::Cancel);
    }
    match reason {
        "agent-question" => questions(body, choices),
        "review-rounds-used-up"
        | "change-outside-task"
        | "repeated-change-outside-task"
        | "returns-used-up" => {
            let note = body.strip_prefix("Q1:").unwrap_or(body).trim();
            Ok(Reply::Note(unquoted(note).to_owned()))
        }
        "human-action-needed" => results(body),
        _ => match word(body) {
            ("RETRY", "") => Ok(Reply::Retry),
            ("ARGANI", "") => Ok(Reply::Argani),
            ("APPROVE", "") => Ok(Reply::Approve),
            ("DONE", rest) => done(rest),
            _ => Err(1),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_the_text_of_a_command() {
        let found = command("answer fix-form in ~/web, Q1: \"a  b\"\n").unwrap();
        assert_eq!(found.directory, Some("~/web"));
        assert_eq!(found.rest, "Q1: \"a  b\"");
        // A code needs no directory, so `in` is part of the note.
        let found = command("rework WEB-12 in the header").unwrap();
        assert_eq!((found.directory, found.rest), (None, "in the header"));
        for text in ["", "answer", "approve WEB-12", "link slug in"] {
            assert_eq!(command(text), None, "{text}");
        }
    }

    #[test]
    fn reads_the_answers_of_the_questions() {
        let choices = [true, true, false];
        let found = reply(
            "agent-question",
            &choices,
            "Q1: 2 Q2: 1,3 Q3: \"main Q1: color\"",
        );
        let Ok(Reply::Questions(replies)) = found else {
            panic!("{found:?}");
        };
        assert!(matches!(&replies[0], (1, QuestionReply::Choices(n)) if n == &[2]));
        assert!(matches!(&replies[1], (2, QuestionReply::Choices(n)) if n == &[1, 3]));
        assert!(matches!(&replies[2], (3, QuestionReply::Text(t)) if t == "main Q1: color"));
        assert_eq!(
            reply("agent-question", &choices, "Q3: two words").err(),
            Some(3)
        );
        assert_eq!(reply("agent-question", &choices, "2").err(), Some(1));
        let whole = reply("agent-question", &[false], "the main color");
        assert!(matches!(whole, Ok(Reply::Questions(replies))
            if matches!(&replies[0].1, QuestionReply::Text(t) if t == "the main color")));
    }

    #[test]
    fn reads_the_words_of_the_other_reasons() {
        assert!(matches!(
            reply("agent-failed", &[], "RETRY"),
            Ok(Reply::Retry)
        ));
        assert!(reply("agent-failed", &[], "MAYBE").is_err());
        assert!(matches!(
            reply("handover-uncertain", &[], "DONE https://x/1 \"by hand\""),
            Ok(Reply::Done {
                link: Some(_),
                note: Some(_)
            })
        ));
        assert!(matches!(
            reply("human-action-needed", &[], "AC-1 PASS AC-2 FAIL \"late\""),
            Ok(Reply::Results { results, note: Some(_) }) if results == [(1, true), (2, false)]
        ));
        assert_eq!(visit("V3 CANCEL"), (Some(3), "CANCEL"));
        assert_eq!(visit("Very good"), (None, "Very good"));
    }
}
