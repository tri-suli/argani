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
    let secrets = secrets(environment);
    // A lower rank names the marker of ranges that overlap: a key first, then the longest value.
    let mut found: Vec<(Range<usize>, usize)> = private_keys(text)
        .into_iter()
        .map(|range| (range, 0))
        .collect();
    for (rank, (_, value)) in (1..).zip(&secrets) {
        for start in 0..text.len() {
            if text[start..].starts_with(value) {
                found.push((start..start + value.len(), rank));
            }
        }
    }
    found.sort_by_key(|(range, rank)| (range.start, *rank));
    // Ranges that overlap become one, so that no part of either value stays.
    found.dedup_by(|next, kept| {
        let overlaps = next.0.start < kept.0.end;
        if overlaps {
            kept.0.end = kept.0.end.max(next.0.end);
            kept.1 = kept.1.min(next.1);
        }
        overlaps
    });
    let mut out = Vec::with_capacity(text.len());
    let mut copied = 0;
    for (range, rank) in found {
        out.extend_from_slice(&text[copied..range.start]);
        match rank.checked_sub(1).and_then(|index| secrets.get(index)) {
            Some((name, _)) => out.extend_from_slice(format!("[redacted:{name}]").as_bytes()),
            None => out.extend_from_slice(PRIVATE_KEY_MARKER.as_bytes()),
        }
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

/// Every block from the line that begins a private key to the line that ends it. A block without
/// an end reaches to the last line that can be part of it, so that half a key is not shown.
fn private_keys(text: &[u8]) -> Vec<Range<usize>> {
    let mut blocks = Vec::new();
    let mut begun = None;
    // Where the open block stops if no line ends it.
    let mut cut = None;
    let mut start = 0;
    for line in text.split_inclusive(|&byte| byte == b'\n') {
        let body = line.strip_suffix(b"\n").unwrap_or(line);
        let body = body.strip_suffix(b"\r").unwrap_or(body);
        // Only the last of each decides what the line leaves open: blocks can be joined on it.
        let opens = last_boundary(body, b"-----BEGIN ");
        let closes = last_boundary(body, b"-----END ");
        if opens.is_some() {
            if let (Some(from), Some(end)) = (begun, cut) {
                blocks.push(from..end);
                begun = None;
            }
            begun.get_or_insert(start);
            cut = None;
        } else if begun.is_some() && closes.is_none() && !key_content(body) {
            cut.get_or_insert(start - 1);
        }
        if closes.is_some()
            && closes > opens
            && let Some(from) = begun.take()
        {
            blocks.push(from..start + body.len());
            cut = None;
        }
        start += line.len();
    }
    blocks.extend(begun.map(|from| from..cut.unwrap_or(text.len())));
    blocks
}

/// Whether a line can be inside a PEM block: base64, one of its headers, or blank.
fn key_content(line: &[u8]) -> bool {
    let line = line.trim_ascii();
    let base64 = |byte: &u8| byte.is_ascii_alphanumeric() || b"+/=".contains(byte);
    line.iter().all(base64) || line.starts_with(b"Proc-Type:") || line.starts_with(b"DEK-Info:")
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
