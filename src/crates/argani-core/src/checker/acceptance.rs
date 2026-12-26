//! `acceptance.md`: the result and evidence of every criterion of one round.

use std::collections::{BTreeMap, BTreeSet};

use argani_messages::key;

use super::artifact::positive;
use super::document::{CodeBlock, Document, Line, field};
use super::shape::{is_filler, item};
use super::task_folder::is_temporary;
use super::verification::{self, EVIDENCE_KINDS, Method, collapsed, values};
use super::violation::Report;
use super::{Context, EvidenceFile, Moment, Redacted};

const DEVIATIONS: &str = "Request deviations";
const MOST_FILE_BYTES: u64 = 5 * 1024 * 1024;
const MOST_OUTPUT_BYTES: usize = 200 * 1024;
const MOST_OUTPUT_LINES: usize = 200;
const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";
const JPEG: &[u8] = &[0xFF, 0xD8, 0xFF];

/// One `Evidence:` line with its code block.
enum Proof<'a> {
    Output(&'a str),
    Quote {
        path: &'a str,
        first: usize,
        last: usize,
        content: &'a str,
    },
    Log(&'a str),
    Screenshot(&'a str),
    Human {
        visit: u32,
        note: &'a str,
    },
}

impl Proof<'_> {
    fn kind(&self) -> &'static str {
        match self {
            Self::Output(_) => "output",
            Self::Quote { .. } => "quote",
            Self::Log(_) => "log",
            Self::Screenshot(_) => "screenshot",
            Self::Human { .. } => "human",
        }
    }
}

/// The evidence that `value` names; `None` when it is not whole, such as a quote without its block.
fn proof<'a>(value: &'a str, block: Option<&'a CodeBlock>) -> Option<Proof<'a>> {
    let (kind, rest) = value.split_once(' ').unwrap_or((value, ""));
    let rest = rest.trim();
    let content = block.map(|block| block.content.as_str());
    match kind {
        "output" if rest.is_empty() => content.map(Proof::Output),
        "quote" => {
            let (path, lines) = rest.rsplit_once(':')?;
            let (first, last) = lines.split_once('-').unwrap_or((lines, lines));
            let number = |text: &str| text.parse::<usize>().ok().filter(|line| *line > 0);
            let (first, last) = (number(first)?, number(last)?);
            (first <= last && !path.is_empty()).then_some(Proof::Quote {
                path,
                first,
                last,
                content: content?,
            })
        }
        "log" => (!rest.is_empty()).then_some(Proof::Log(rest)),
        "screenshot" => {
            let (path, description) = rest.split_once(" — ")?;
            (!description.trim().is_empty()).then_some(Proof::Screenshot(path.trim()))
        }
        "human" => Some(Proof::Human {
            visit: positive(rest)?,
            note: content.unwrap_or_default(),
        }),
        _ => None,
    }
}

/// What a file of `evidence/` is referred to as.
struct Reference {
    criterion: u32,
    screenshot: bool,
}

type References<'a> = BTreeMap<&'a str, Vec<Reference>>;

/// What the verification says about a criterion.
struct Expected<'a> {
    claim: String,
    method: Option<Method>,
    kinds: Vec<&'a str>,
}

/// The entry of one criterion.
struct Recorded<'a> {
    criterion: u32,
    line: usize,
    body: &'a [Line],
    proofs: Vec<Proof<'a>>,
    /// The `Evidence:` lines that name no whole evidence, as written.
    broken: Vec<&'a str>,
}

impl<'a> Recorded<'a> {
    /// The value of a `key:` line that must appear exactly once.
    fn only(&self, key: &str) -> Option<&'a str> {
        match values(self.body, key)[..] {
            [value] => Some(value),
            _ => None,
        }
    }
}

pub(super) fn check(
    round: u32,
    document: &Document,
    context: &Context<'_>,
    moment: Moment<'_>,
    report: &mut Report,
) {
    let round = round.to_string();
    let written = document.head_values("Round");
    if !matches!(written.as_slice(), [(_, value)] if *value == round) {
        report
            .add(key::ROUND_LINE_INVALID)
            .line(written.last().map(|(line, _)| *line))
            .value("round", round.clone());
    }
    let verification = Document::read(context.verification);
    let expected: BTreeMap<u32, Expected<'_>> = verification::entries(&verification)
        .iter()
        .map(|entry| {
            let expected = Expected {
                claim: entry.claim.clone(),
                method: entry.method(),
                kinds: known_kinds(&entry.evidence_kinds()),
            };
            (entry.number, expected)
        })
        .collect();
    let entries = recorded(document);

    // How often each criterion has an entry, and the line of its last one.
    let answered: BTreeSet<u32> = context
        .answers
        .iter()
        .map(|answer| answer.criterion)
        .collect();
    let mut counts: BTreeMap<u32, (usize, Option<usize>)> = expected
        .iter()
        .filter(|(number, expected)| {
            // A human action has no entry until the human has answered for this round.
            expected.method != Some(Method::HumanAction) || answered.contains(number)
        })
        .map(|(number, _)| (*number, (0, None)))
        .collect();
    for entry in &entries {
        let (count, line) = counts.entry(entry.criterion).or_default();
        *count += 1;
        *line = Some(entry.line);
    }
    for (number, (count, line)) in counts {
        if count != 1 {
            report
                .add(key::ACCEPTANCE_ENTRY_MISSING)
                .line(line)
                .ac(number);
        }
    }
    stray_headings(document, report);

    let mut references = References::new();
    let mut read = BTreeMap::new();
    for entry in &entries {
        let expected = expected.get(&entry.criterion);
        claim_and_result(entry, expected, report);
        missing_evidence(entry, expected, report);
        large_output(entry, report);
        for proof in &entry.proofs {
            match proof {
                Proof::Log(path) | Proof::Screenshot(path) => {
                    references.entry(path).or_default().push(Reference {
                        criterion: entry.criterion,
                        screenshot: matches!(proof, Proof::Screenshot(_)),
                    });
                }
                _ => {}
            }
        }
        quotes(entry, moment, &mut read, report);
        human(entry, expected, context, report);
    }
    files(context.evidence, &references, report);
    deviations(document, &round, report);
}

fn recorded(document: &Document) -> Vec<Recorded<'_>> {
    document
        .sections()
        .filter_map(|(heading, name, body)| {
            let criterion = positive(name.strip_prefix("AC-")?)?;
            let mut proofs = Vec::new();
            let mut broken = Vec::new();
            for line in body.iter().filter(|line| !line.code) {
                let Some(value) = field(&line.text, "Evidence") else {
                    continue;
                };
                match proof(value, document.block_after(line.number)) {
                    Some(proof) => proofs.push(proof),
                    None => broken.push(line.text.trim()),
                }
            }
            Some(Recorded {
                criterion,
                line: heading.number,
                body,
                proofs,
                broken,
            })
        })
        .collect()
}

/// Headings that start like an entry but name no criterion.
fn stray_headings(document: &Document, report: &mut Report) {
    for (heading, name, _) in document.sections() {
        if name
            .strip_prefix("AC-")
            .is_some_and(|number| positive(number).is_none())
        {
            report
                .add(key::ACCEPTANCE_ENTRY_MISSING)
                .line(heading.number)
                .value("ac", name);
        }
    }
}

/// Whether a `Result:` says that the criterion passed.
fn passed(value: Option<&str>) -> Option<bool> {
    match value? {
        "PASS" => Some(true),
        "FAIL" => Some(false),
        _ => None,
    }
}

pub(super) fn results(document: &Document) -> BTreeMap<u32, bool> {
    recorded(document)
        .iter()
        .filter_map(|entry| Some((entry.criterion, passed(entry.only("Result"))?)))
        .collect()
}

fn claim_and_result(entry: &Recorded<'_>, expected: Option<&Expected<'_>>, report: &mut Report) {
    let claim = entry.only("Claim").map(collapsed);
    if claim.is_none() || claim.as_ref() != expected.map(|expected| &expected.claim) {
        report
            .add(key::ACCEPTANCE_CLAIM_MISMATCH)
            .line(entry.line)
            .ac(entry.criterion);
    }
    let result = entry.only("Result");
    let exits = values(entry.body, "Exit code");
    let exit_is_lawful = match exits[..] {
        [] => expected.is_none_or(|expected| expected.method != Some(Method::Command)),
        [code] => code
            .parse::<i32>()
            .is_ok_and(|code| code == 0 || result != Some("PASS")),
        _ => false,
    };
    if passed(result).is_none() || !exit_is_lawful {
        report
            .add(key::ACCEPTANCE_RESULT_INVALID)
            .line(entry.line)
            .ac(entry.criterion);
    }
}

/// Each lawful kind among `named`, once.
fn known_kinds(named: &[&str]) -> Vec<&'static str> {
    let named: BTreeSet<&str> = named.iter().copied().collect();
    EVIDENCE_KINDS
        .into_iter()
        .filter(|kind| named.contains(kind))
        .collect()
}

/// The kinds of evidence the method of a criterion asks for.
fn required<'a>(expected: Option<&Expected<'a>>) -> Vec<&'a str> {
    match expected.and_then(|expected| expected.method) {
        Some(Method::Command) => vec!["output"],
        Some(Method::HumanAction) => vec!["human"],
        Some(Method::AgentCheck) => expected
            .into_iter()
            .flat_map(|expected| expected.kinds.iter().copied())
            .collect(),
        None => Vec::new(),
    }
}

fn missing_evidence(entry: &Recorded<'_>, expected: Option<&Expected<'_>>, report: &mut Report) {
    let explained = expected.is_some_and(|expected| expected.method == Some(Method::AgentCheck))
        && entry.only("Result") == Some("FAIL")
        && entry
            .only("Explanation")
            .is_some_and(|text| !text.is_empty());
    // A broken line is quoted whole, in place of the bare kind that it failed to give.
    let gives = |line: &&str, kind: &str| {
        field(line, "Evidence").and_then(|value| value.split_whitespace().next()) == Some(kind)
    };
    let mut missing: Vec<String> = required(expected)
        .into_iter()
        .filter(|kind| {
            !explained
                && !entry.proofs.iter().any(|proof| proof.kind() == *kind)
                && !entry.broken.iter().any(|line| gives(line, kind))
        })
        .map(str::to_owned)
        .collect();
    let broken: BTreeSet<&str> = entry.broken.iter().copied().collect();
    missing.extend(broken.iter().map(|line| format!("'{line}'")));
    if !explained && entry.proofs.is_empty() && missing.is_empty() {
        missing = EVIDENCE_KINDS.map(str::to_owned).to_vec();
    }
    if !missing.is_empty() {
        report
            .add(key::EVIDENCE_MISSING)
            .line(entry.line)
            .ac(entry.criterion)
            .value("kind", missing.join(", "));
    }
}

fn large_output(entry: &Recorded<'_>, report: &mut Report) {
    let logged = entry
        .proofs
        .iter()
        .any(|proof| matches!(proof, Proof::Log(_)));
    let too_large = entry.proofs.iter().any(|proof| match proof {
        Proof::Output(content) if logged => content.lines().count() > MOST_OUTPUT_LINES,
        Proof::Output(content) => content.len() > MOST_OUTPUT_BYTES,
        _ => false,
    });
    if too_large {
        let limit = if logged { "> 200" } else { "> 200 KB" };
        report
            .add(key::EVIDENCE_OUTPUT_TOO_LARGE)
            .line(entry.line)
            .ac(entry.criterion)
            .value("problem", limit);
    }
}

/// Compares the quotes being recorded with the working directory, reading each file once.
fn quotes<'a>(
    entry: &Recorded<'a>,
    moment: Moment<'_>,
    read: &mut BTreeMap<&'a str, Option<Redacted>>,
    report: &mut Report,
) {
    let Moment::Write(environment) = moment else {
        return;
    };
    if !environment.recorded_criteria.contains(&entry.criterion) {
        return;
    }
    for proof in &entry.proofs {
        let Proof::Quote {
            path,
            first,
            last,
            content,
        } = proof
        else {
            continue;
        };
        let file = read
            .entry(path)
            .or_insert_with(|| (environment.working_file)(path));
        let matches = file.as_ref().is_some_and(|file| {
            let lines: Vec<&str> = file
                .0
                .lines()
                .skip(first - 1)
                .take(last - first + 1)
                .collect();
            lines.len() == last - first + 1 && content.lines().eq(lines)
        });
        if !matches {
            report
                .add(key::EVIDENCE_QUOTE_MISMATCH)
                .line(entry.line)
                .ac(entry.criterion)
                .value("path", *path)
                .value("lines", format!("{first}-{last}"));
        }
    }
}

/// Holds human evidence against the answers recorded in `needs-human.md`.
fn human(
    entry: &Recorded<'_>,
    expected: Option<&Expected<'_>>,
    context: &Context<'_>,
    report: &mut Report,
) {
    let proofs: Vec<(u32, &str)> = entry
        .proofs
        .iter()
        .filter_map(|proof| match proof {
            Proof::Human { visit, note } => Some((*visit, *note)),
            _ => None,
        })
        .collect();
    let human_action =
        expected.is_some_and(|expected| expected.method == Some(Method::HumanAction));
    let mut mismatch = |visit: u32, problem: &'static str| {
        report
            .add(key::EVIDENCE_HUMAN_MISMATCH)
            .line(entry.line)
            .ac(entry.criterion)
            .value("visit", visit.to_string())
            .value("problem", problem);
    };
    if let [_, (visit, _), ..] = proofs[..] {
        mismatch(visit, "Evidence: human");
    }
    for (visit, note) in proofs {
        let answer = context
            .answers
            .iter()
            .find(|answer| answer.visit == visit && answer.criterion == entry.criterion);
        let Some(answer) = answer.filter(|_| human_action) else {
            mismatch(visit, "Evidence: human");
            continue;
        };
        let result = if answer.passed { "PASS" } else { "FAIL" };
        if entry.only("Result") != Some(result) {
            mismatch(visit, "Result:");
        }
        if note.trim_end() != answer.note.trim_end() {
            mismatch(visit, "~~~");
        }
    }
}

/// Whether `path` reads `evidence/ac-<n>-<description>.<ext>` for every entry that names it.
fn is_named_for(path: &str, references: &[Reference]) -> bool {
    let word = |text: &str| {
        !text.is_empty()
            && text
                .bytes()
                .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-')
    };
    let parts = path
        .strip_prefix("evidence/ac-")
        .and_then(|name| name.rsplit_once('.'))
        .and_then(|(stem, extension)| {
            let (number, description) = stem.split_once('-')?;
            (word(description) && word(extension)).then(|| positive(number))?
        });
    parts.is_some_and(|number| {
        references
            .iter()
            .all(|reference| reference.criterion == number)
    })
}

fn files(evidence: &[EvidenceFile<'_>], references: &References<'_>, report: &mut Report) {
    let present: BTreeMap<&str, &EvidenceFile<'_>> = evidence
        .iter()
        .filter(|file| !is_temporary(file.path))
        .map(|file| (file.path, file))
        .collect();
    for (path, referred) in references {
        if !present.contains_key(path) {
            for reference in referred {
                report
                    .add(key::EVIDENCE_FILE_MISSING)
                    .ac(reference.criterion)
                    .value("path", *path);
            }
        }
    }
    for (path, file) in present {
        let referred = references.get(path).map_or(&[][..], Vec::as_slice);
        if file.size > MOST_FILE_BYTES {
            report
                .add(key::EVIDENCE_FILE_TOO_LARGE)
                .value("path", path)
                .value("size", format!("{} B", file.size));
        }
        if !is_named_for(path, referred) {
            report
                .add(key::EVIDENCE_FILE_NAME_INVALID)
                .value("path", path)
                .value("problem", path.rsplit('/').next().unwrap_or(path));
        }
        if referred.is_empty() {
            report.add(key::EVIDENCE_FILE_ORPHAN).value("path", path);
        }
        for reference in referred {
            // A file the caller could not read is not lawful.
            let (lawful, kind) = if reference.screenshot {
                let image = |content: &[u8]| content.starts_with(PNG) || content.starts_with(JPEG);
                (file.content.is_some_and(image), "screenshot")
            } else {
                let text = |content| std::str::from_utf8(content).is_ok();
                (file.content.is_some_and(text), "log")
            };
            if !lawful {
                report
                    .add(key::EVIDENCE_FILE_INVALID)
                    .ac(reference.criterion)
                    .value("path", path)
                    .value("kind", kind);
            }
        }
    }
}

fn deviations(document: &Document, round: &str, report: &mut Report) {
    if !document.has_section(DEVIATIONS) {
        return;
    }
    let lines: Vec<&Line> = document
        .section(DEVIATIONS)
        .into_iter()
        .filter(|line| !line.blank())
        .collect();
    let wrong = lines
        .iter()
        .find(|line| line.code || item(&line.text).is_none_or(is_filler));
    if wrong.is_some() || lines.is_empty() {
        let problem = wrong.map_or_else(|| format!("## {DEVIATIONS}"), |line| line.text.clone());
        report
            .add(key::ACCEPTANCE_DEVIATION_INVALID)
            .line(wrong.map(|line| line.number))
            .value("round", round)
            .value("problem", problem);
    }
}

#[cfg(test)]
mod tests;
