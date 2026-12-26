//! Redaction of secrets (FR-QAS-026, PRD-14 10.7). It comes before every cut of the text (KP-90),
//! so callers cut what these functions return and never what a program wrote.

use std::ffi::OsString;
use std::io;
use std::ops::Range;
use std::path::Path;

use crate::checker::Redacted;
use crate::runner::RawOutput;

/// A variable holds a secret when its name contains one of these, in any case.
const SECRET_NAMES: [&str; 9] = [
    "TOKEN",
    "SECRET",
    "PASSWORD",
    "PASSWD",
    "API_KEY",
    "APIKEY",
    "PRIVATE_KEY",
    "ACCESS_KEY",
    "CREDENTIAL",
];
/// A shorter value is not redacted, because it would also match ordinary text.
const SHORTEST_SECRET: usize = 8;
const PRIVATE_KEY_MARKER: &str = "[redacted:private-key]";

/// `text` with every private key block and every secret value of `environment` replaced by its
/// marker. Bytes that are not UTF-8 are replaced only after that, so that a value that is not
/// UTF-8 is found too.
pub fn redact(text: &[u8], environment: &[(OsString, OsString)]) -> String {
    let mut found: Vec<(Range<usize>, String)> = private_keys(text)
        .into_iter()
        .map(|range| (range, PRIVATE_KEY_MARKER.to_owned()))
        .collect();
    for (name, value) in secrets(environment) {
        for start in 0..text.len() {
            if text[start..].starts_with(value) {
                cover(&mut found, start..start + value.len(), || {
                    format!("[redacted:{name}]")
                });
            }
        }
    }
    found.sort_by_key(|(range, _)| range.start);
    let mut out = Vec::with_capacity(text.len());
    let mut copied = 0;
    for (range, marker) in found {
        out.extend_from_slice(&text[copied..range.start]);
        out.extend_from_slice(marker.as_bytes());
        copied = range.end;
    }
    out.extend_from_slice(&text[copied..]);
    String::from_utf8_lossy(&out).into_owned()
}

/// The redacted output of a program, the only way it leaves the runner.
pub fn output(raw: &RawOutput, environment: &[(OsString, OsString)]) -> io::Result<String> {
    raw.read().map(|text| redact(&text, environment))
}

/// A file of the working directory as quotes are compared with it (KP-357), or `None` when it
/// cannot be read.
pub fn working_file(path: &Path, environment: &[(OsString, OsString)]) -> Option<Redacted> {
    std::fs::read(path)
        .ok()
        .map(|text| Redacted(redact(&text, environment)))
}

/// The secret variables with their values, longest value first and then by name.
fn secrets(environment: &[(OsString, OsString)]) -> Vec<(String, &[u8])> {
    let mut secrets: Vec<(String, &[u8])> = environment
        .iter()
        .filter_map(|(name, value)| {
            let name = name.to_string_lossy().into_owned();
            let upper = name.to_uppercase();
            (SECRET_NAMES.iter().any(|part| upper.contains(part))
                && value.to_string_lossy().chars().count() >= SHORTEST_SECRET)
                .then_some((name, value.as_encoded_bytes()))
        })
        .collect();
    secrets.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
    secrets
}

/// Adds `range` to what is redacted. A range inside one that is there adds nothing; one that
/// overlaps others becomes one range with them and keeps the marker of the first of them, so that
/// no part of either value stays.
fn cover(
    found: &mut Vec<(Range<usize>, String)>,
    range: Range<usize>,
    marker: impl FnOnce() -> String,
) {
    let overlaps = |other: &Range<usize>| other.start < range.end && range.start < other.end;
    let Some(first) = found.iter().position(|(other, _)| overlaps(other)) else {
        found.push((range, marker()));
        return;
    };
    let mut union = range.clone();
    for (other, _) in found.iter().filter(|(other, _)| overlaps(other)) {
        union = union.start.min(other.start)..union.end.max(other.end);
    }
    let kept = found[first].1.clone();
    found.retain(|(other, _)| !overlaps(other));
    found.push((union, kept));
}

/// Every block from the line that begins a private key to the line that ends it. A block without
/// an end reaches to the end of the text, so that half a key is not shown.
fn private_keys(text: &[u8]) -> Vec<Range<usize>> {
    let mut blocks = Vec::new();
    let mut begun = None;
    let mut start = 0;
    for line in text.split_inclusive(|&byte| byte == b'\n') {
        let body = line.strip_suffix(b"\n").unwrap_or(line);
        let body = body.strip_suffix(b"\r").unwrap_or(body);
        // Only the last of each decides what the line leaves open: blocks can be joined on it.
        let opens = last_boundary(body, b"-----BEGIN ");
        let closes = last_boundary(body, b"-----END ");
        if opens.is_some() {
            begun.get_or_insert(start);
        }
        if closes.is_some()
            && closes > opens
            && let Some(from) = begun.take()
        {
            blocks.push(from..start + body.len());
        }
        start += line.len();
    }
    blocks.extend(begun.map(|from| from..text.len()));
    blocks
}

/// Where the last `opening` with a label that ends with `PRIVATE KEY` and then five dashes is.
fn last_boundary(line: &[u8], opening: &[u8]) -> Option<usize> {
    (0..line.len()).rev().find(|&at| {
        line[at..].strip_prefix(opening).is_some_and(|label| {
            position(label, b"-----").is_some_and(|end| label[..end].ends_with(b"PRIVATE KEY"))
        })
    })
}

fn position(line: &[u8], wanted: &[u8]) -> Option<usize> {
    line.windows(wanted.len()).position(|part| part == wanted)
}

#[cfg(test)]
mod tests;
