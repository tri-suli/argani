//! `verification.md`: one entry per criterion with its reasoning and its method.

use std::collections::{BTreeMap, BTreeSet};

use argani_messages::key;

use super::artifact::positive;
use super::document::{Document, Line, field};
use super::intent::criteria;
use super::shape::is_filler;
use super::violation::Report;
use super::{Context, Moment, command};

pub(super) const EVIDENCE_KINDS: [&str; 4] = ["output", "quote", "log", "screenshot"];
const HUMAN_REASONS: [&str; 3] = ["external-device", "privileged-access", "credentials"];
const REASONING: [&str; 3] = ["Observable", "Rationale", "Fails when"];
/// Phrases that hand a check to a human.
const HUMAN_PHRASES: [&str; 10] = [
    "oleh manusia",
    "manusia memeriksa",
    "manusia menguji",
    "secara manual",
    "diperiksa manual",
    "by a human",
    "a human checks",
    "human verifies",
    "manually",
    "by hand",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Method {
    Command,
    AgentCheck,
    HumanAction,
}

impl Method {
    fn read(value: &str) -> Option<Self> {
        match value {
            "command" => Some(Self::Command),
            "agent-check" => Some(Self::AgentCheck),
            "human-action" => Some(Self::HumanAction),
            _ => None,
        }
    }

    fn fields(self) -> &'static [&'static str] {
        match self {
            Self::Command => &["Run"],
            Self::AgentCheck => &["Check", "Evidence"],
            Self::HumanAction => &["Reason", "Searched", "Steps"],
        }
    }
}

/// A `## AC-n: <claim>` entry.
pub(super) struct Entry<'a> {
    pub(super) number: u32,
    pub(super) claim: String,
    line: usize,
    body: &'a [Line],
}

impl<'a> Entry<'a> {
    /// The values of every `key:` line outside code blocks.
    pub(super) fn values(&self, key: &str) -> Vec<&'a str> {
        values(self.body, key)
    }

    pub(super) fn method(&self) -> Option<Method> {
        match self.values("Method").as_slice() {
            [value] => Method::read(value),
            _ => None,
        }
    }

    /// The kinds that `Evidence:` names.
    pub(super) fn evidence_kinds(&self) -> Vec<&'a str> {
        self.values("Evidence")
            .iter()
            .flat_map(|value| value.split(','))
            .map(str::trim)
            .collect()
    }
}

pub(super) fn values<'a>(lines: impl IntoIterator<Item = &'a Line>, key: &str) -> Vec<&'a str> {
    lines
        .into_iter()
        .filter(|line| !line.code)
        .filter_map(|line| field(&line.text, key))
        .collect()
}

/// Spaces collapsed, so that claims compare as they read.
pub(crate) fn collapsed(claim: &str) -> String {
    claim.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The number and claim of an `AC-n: <claim>` heading.
fn numbered_entry(name: &str) -> Option<(u32, &str)> {
    let (number, claim) = name.strip_prefix("AC-")?.split_once(':')?;
    Some((positive(number)?, claim))
}

pub(super) fn entries(document: &Document) -> Vec<Entry<'_>> {
    document
        .sections()
        .filter_map(|(heading, name, body)| {
            let (number, claim) = numbered_entry(name)?;
            Some(Entry {
                number,
                claim: collapsed(claim),
                line: heading.number,
                body,
            })
        })
        .collect()
}

pub(super) fn check(
    document: &Document,
    spec: &Document,
    context: &Context<'_>,
    moment: Moment<'_>,
    report: &mut Report,
) {
    let entries = entries(document);
    match_intent(&entries, &Document::read(context.intent), report);
    for (heading, name, _) in document.sections() {
        if name.starts_with("AC-") && numbered_entry(name).is_none() {
            report
                .add(key::VERIFICATION_ENTRY_MISSING)
                .line(heading.number)
                .value("problem", name);
        }
    }
    let listed = listed_paths(spec);
    for entry in &entries {
        reasoning(entry, report);
        verification(entry, context, moment, &listed, report);
    }
}

fn match_intent(entries: &[Entry<'_>], intent: &Document, report: &mut Report) {
    let claims: BTreeMap<u32, String> = criteria(intent)
        .iter()
        .map(|criterion| (criterion.position, collapsed(criterion.claim)))
        .collect();
    // How often each number has an entry, and the line of its last one.
    let mut counts: BTreeMap<u32, (usize, Option<usize>)> =
        claims.keys().map(|number| (*number, (0, None))).collect();
    let mut previous = 0;
    for entry in entries {
        let (count, line) = counts.entry(entry.number).or_default();
        *count += 1;
        *line = Some(entry.line);
        if entry.number < previous {
            report
                .add(key::VERIFICATION_ORDER_INVALID)
                .line(entry.line)
                .ac(entry.number)
                .value("n", claims.len().to_string())
                .value("previous", format!("AC-{previous}"));
        }
        previous = entry.number;
        if claims
            .get(&entry.number)
            .is_some_and(|claim| *claim != entry.claim)
        {
            report
                .add(key::AC_CLAIM_CHANGED)
                .line(entry.line)
                .ac(entry.number);
        }
    }
    for (number, (count, line)) in counts {
        if count != 1 || !claims.contains_key(&number) {
            report
                .add(key::VERIFICATION_ENTRY_MISSING)
                .line(line)
                .ac(number)
                .value("problem", format!("AC-{number}"));
        }
    }
}

/// The first part of an entry that breaks the fixed chain of reasoning.
fn reasoning_problem(entry: &Entry<'_>) -> Option<String> {
    let position = |name| {
        entry
            .body
            .iter()
            .position(|line| line.subsection_name() == Some(name))
    };
    let Some(reasoning) = position("Reasoning") else {
        return Some("### Reasoning".to_owned());
    };
    let Some(verification) = position("Verification").filter(|at| *at > reasoning) else {
        return Some("### Verification".to_owned());
    };
    let lines: Vec<&Line> = entry.body[reasoning + 1..verification]
        .iter()
        .filter(|line| !line.blank())
        .collect();
    for (index, name) in REASONING.iter().enumerate() {
        let value = lines
            .get(index)
            .filter(|line| !line.code)
            .and_then(|line| field(&line.text, name));
        if value.is_none_or(is_filler) {
            return Some(format!("{name}:"));
        }
    }
    (lines.len() > REASONING.len()).then(|| "### Reasoning".to_owned())
}

fn reasoning(entry: &Entry<'_>, report: &mut Report) {
    if let Some(problem) = reasoning_problem(entry) {
        report
            .add(key::VERIFICATION_REASONING_INVALID)
            .line(entry.line)
            .ac(entry.number)
            .value("problem", problem);
    }
}

fn verification(
    entry: &Entry<'_>,
    context: &Context<'_>,
    moment: Moment<'_>,
    listed: &BTreeSet<&str>,
    report: &mut Report,
) {
    let methods = entry.values("Method");
    if let [value] = methods.as_slice()
        && value.eq_ignore_ascii_case("manual")
    {
        report
            .add(key::AC_VERIFY_MANUAL)
            .line(entry.line)
            .ac(entry.number);
        return;
    }
    let Some(method) = entry.method() else {
        let problem = format!("Method: {}", methods.join(", "));
        method_invalid(entry, problem, report);
        return;
    };
    let in_verification = entry
        .body
        .iter()
        .skip_while(|line| line.subsection_name() != Some("Verification"))
        .any(|line| field(&line.text, "Method").is_some());
    if !in_verification {
        method_invalid(entry, "Method:".to_owned(), report);
    }
    for other in [Method::Command, Method::AgentCheck, Method::HumanAction] {
        for name in other.fields() {
            let count = entry.values(name).len();
            // A repeated `Reason:` has a rule of its own.
            let repeated = other == method && count > 1 && *name != "Reason";
            if repeated || other != method && count > 0 {
                method_invalid(entry, format!("{name}:"), report);
            }
        }
    }
    match method {
        Method::Command => command_entry(entry, moment, listed, report),
        Method::AgentCheck => agent_check(entry, moment, report),
        Method::HumanAction => human_action(entry, context, report),
    }
}

fn method_invalid(entry: &Entry<'_>, problem: String, report: &mut Report) {
    report
        .add(key::AC_METHOD_INVALID)
        .line(entry.line)
        .ac(entry.number)
        .value("problem", problem);
}

/// The value of a field that must hold something, reported under `rule` otherwise.
fn filled<'a>(
    entry: &Entry<'a>,
    name: &str,
    rule: argani_messages::Key,
    report: &mut Report,
) -> Option<&'a str> {
    let value = entry.values(name).first().copied().unwrap_or_default();
    if is_filler(value) {
        report
            .add(rule)
            .line(entry.line)
            .ac(entry.number)
            .value("field", format!("{name}:"))
            .value("value", value);
        return None;
    }
    Some(value)
}

fn command_entry(
    entry: &Entry<'_>,
    moment: Moment<'_>,
    listed: &BTreeSet<&str>,
    report: &mut Report,
) {
    let Some(value) = filled(entry, "Run", key::AC_VERIFY_MISSING, report) else {
        return;
    };
    let run = command::unwrapped(value);
    let Some(program) = command::program(run) else {
        report
            .add(key::AC_COMMAND_UNPARSABLE)
            .line(entry.line)
            .ac(entry.number)
            .value("problem", run);
        return;
    };
    let (Moment::Write(environment) | Moment::Action(environment)) = moment else {
        return;
    };
    let found = command::is_builtin(&program)
        || listed.contains(program.trim_start_matches("./"))
        || !program.is_empty() && (environment.program_exists)(&program);
    if !found {
        report
            .add(key::AC_COMMAND_NOT_FOUND)
            .line(entry.line)
            .ac(entry.number)
            .value("program", program);
    }
}

/// The phrase as whole words, in any case.
fn human_phrase(check: &str) -> Option<&'static str> {
    let check = collapsed(check).to_lowercase();
    HUMAN_PHRASES.into_iter().find(|phrase| {
        check.match_indices(phrase).any(|(start, _)| {
            let outside = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
            outside(check[..start].chars().next_back())
                && outside(check[start + phrase.len()..].chars().next())
        })
    })
}

fn agent_check(entry: &Entry<'_>, moment: Moment<'_>, report: &mut Report) {
    if let Some(check) = filled(entry, "Check", key::AC_VERIFY_MISSING, report)
        && let Some(phrase) = human_phrase(check)
    {
        report
            .add(key::AC_CHECK_NAMES_HUMAN)
            .line(entry.line)
            .ac(entry.number)
            .value("phrase", phrase);
    }
    let kinds = entry.evidence_kinds();
    if kinds.is_empty() || kinds.iter().any(|kind| !EVIDENCE_KINDS.contains(kind)) {
        report
            .add(key::AC_EVIDENCE_KIND_INVALID)
            .line(entry.line)
            .ac(entry.number)
            .value("value", kinds.join(", "));
    }
    let (Moment::Write(environment) | Moment::Action(environment)) = moment else {
        return;
    };
    if kinds.contains(&"screenshot") && !environment.screenshot_tool {
        report
            .add(key::SCREENSHOT_TOOL_NOT_FOUND)
            .line(entry.line)
            .ac(entry.number);
    }
}

fn human_action(entry: &Entry<'_>, context: &Context<'_>, report: &mut Report) {
    let allowed: Vec<&str> = HUMAN_REASONS
        .iter()
        .chain(context.human_reasons)
        .copied()
        .collect();
    let reasons = entry.values("Reason");
    if !matches!(reasons.as_slice(), [reason] if allowed.contains(reason)) {
        report
            .add(key::AC_HUMAN_REASON_INVALID)
            .line(entry.line)
            .ac(entry.number)
            .value("reasons", allowed.join(", "))
            .value("value", reasons.join(", "));
    }
    for name in ["Searched", "Steps"] {
        filled(entry, name, key::AC_HUMAN_ACTION_INVALID, report);
    }
}

/// The paths at the start of the items of `## Affected areas`.
fn listed_paths(spec: &Document) -> BTreeSet<&str> {
    spec.section("Affected areas")
        .into_iter()
        .filter(|line| !line.code)
        .filter_map(|line| {
            let item = super::shape::item(&line.text)?;
            let path = match item.strip_prefix('`') {
                Some(rest) => rest.split_once('`')?.0,
                None => item
                    .split_once(char::is_whitespace)
                    .map_or(item, |(first, _)| first)
                    .trim_end_matches([':', ',']),
            };
            Some(path.trim_start_matches("./"))
        })
        .collect()
}

#[cfg(test)]
mod tests;
