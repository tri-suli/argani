//! One file of a unified diff in the form of git (FR-TEC-006 point 6).

use std::fmt::Write;
use std::time::Instant;

use similar::{ChangeTag, TextDiff};

use super::{Error, Result};

const ABSENT: &str = "0000000000000000000000000000000000000000000000000000000000000000";
const NO_NEWLINE: &[u8] = b"\n\\ No newline at end of file\n";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mode {
    File,
    Executable,
    Symlink,
}

impl Mode {
    pub fn of_file(executable: bool) -> Self {
        if executable {
            Mode::Executable
        } else {
            Mode::File
        }
    }

    fn text(self) -> &'static str {
        match self {
            Mode::File => "100644",
            Mode::Executable => "100755",
            Mode::Symlink => "120000",
        }
    }
}

/// One side of a file. `content` is `None` for a binary file and for one above the size limit.
pub(super) struct Side {
    pub mode: Mode,
    pub sha256: String,
    pub content: Option<Vec<u8>>,
}

/// The name in the C style of git when it holds a quote, a backslash, a control character, or a
/// byte that is not UTF-8.
pub(super) fn quoted(prefix: &str, path: &[u8]) -> String {
    let mut text = prefix.to_owned();
    let mut escaped = false;
    for chunk in path.utf8_chunks() {
        for character in chunk.valid().chars() {
            let letter = match character {
                '"' => '"',
                '\\' => '\\',
                '\u{7}' => 'a',
                '\u{8}' => 'b',
                '\t' => 't',
                '\n' => 'n',
                '\u{b}' => 'v',
                '\u{c}' => 'f',
                '\r' => 'r',
                other if other.is_control() => {
                    escaped = true;
                    octal(&mut text, other.encode_utf8(&mut [0; 4]).as_bytes());
                    continue;
                }
                other => {
                    text.push(other);
                    continue;
                }
            };
            escaped = true;
            text.push('\\');
            text.push(letter);
        }
        escaped |= !chunk.invalid().is_empty();
        octal(&mut text, chunk.invalid());
    }
    if escaped { format!("\"{text}\"") } else { text }
}

fn octal(text: &mut String, bytes: &[u8]) {
    for byte in bytes {
        // Writing into a `String` cannot fail.
        let _ = write!(text, "\\{byte:03o}");
    }
}

/// `deadline` also bounds the search of `similar`, which then returns a rough result; `expired`
/// says afterwards that such a result must be thrown away.
pub(super) struct Time<'a> {
    pub deadline: Instant,
    pub expired: &'a mut dyn FnMut() -> bool,
}

impl Time<'_> {
    pub fn check(&mut self) -> Result<()> {
        if (self.expired)() {
            Err(Error::DiffTimeout)
        } else {
            Ok(())
        }
    }
}

/// The text of a side: empty when the file is not there, `None` when it has none to show.
fn content(side: Option<&Side>) -> Option<&[u8]> {
    match side {
        Some(side) => side.content.as_deref(),
        None => Some(&[]),
    }
}

/// The new paths of the files of a patch: of `rename to` and `copy to` lines, and of
/// `diff --git a/<path> b/<path>` lines that name one path twice. A quoted path stays escaped.
pub(crate) fn changed_paths(patch: &[u8]) -> Vec<String> {
    let text = |name: &[u8]| String::from_utf8_lossy(name).trim_matches('"').to_owned();
    let mut paths: Vec<String> = patch
        .split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let moved = line.strip_prefix(b"rename to ");
            if let Some(path) = moved.or_else(|| line.strip_prefix(b"copy to ")) {
                return Some(text(path));
            }
            let names = line.strip_prefix(b"diff --git ")?;
            let (old, new) = names.split_at(names.len() / 2);
            let old = text(old).strip_prefix("a/")?.to_owned();
            let same = text(new.trim_ascii_start()).strip_prefix("b/") == Some(&old);
            same.then_some(old)
        })
        .collect();
    paths.dedup();
    paths
}

/// Appends what turns `old` into `new`; nothing when they are the same.
pub(super) fn write(
    patch: &mut Vec<u8>,
    path: &[u8],
    old: Option<&Side>,
    new: Option<&Side>,
    time: &mut Time,
) -> Result<()> {
    if let (Some(before), Some(after)) = (old, new) {
        // A file that became a link, or a link that became a file.
        if (before.mode == Mode::Symlink) != (after.mode == Mode::Symlink) {
            return write(patch, path, old, None, time)
                .and_then(|()| write(patch, path, None, new, time));
        }
        if before.mode == after.mode && before.sha256 == after.sha256 {
            return Ok(());
        }
    } else if old.is_none() && new.is_none() {
        return Ok(());
    }
    let (a, b) = (quoted("a/", path), quoted("b/", path));
    let mut head = format!("diff --git {a} {b}\n");
    let mode = match (old, new) {
        (Some(before), Some(after)) if before.mode == after.mode => Some(before.mode),
        _ => None,
    };
    match (old, new) {
        (Some(before), Some(after)) if mode.is_none() => {
            let (before, after) = (before.mode.text(), after.mode.text());
            head += &format!("old mode {before}\nnew mode {after}\n");
        }
        (None, Some(after)) => head += &format!("new file mode {}\n", after.mode.text()),
        (Some(before), None) => head += &format!("deleted file mode {}\n", before.mode.text()),
        _ => {}
    }
    let hash = |side: Option<&Side>| side.map_or(ABSENT, |side| side.sha256.as_str()).to_owned();
    head += &format!("index {}..{}", hash(old), hash(new));
    if let Some(mode) = mode {
        head += &format!(" {}", mode.text());
    }
    head.push('\n');
    patch.extend_from_slice(head.as_bytes());
    if old.is_some() && new.is_some() && hash(old) == hash(new) {
        return Ok(());
    }

    let from = if old.is_some() {
        a
    } else {
        "/dev/null".to_owned()
    };
    let to = if new.is_some() {
        b
    } else {
        "/dev/null".to_owned()
    };
    let (Some(before), Some(after)) = (content(old), content(new)) else {
        patch.extend_from_slice(format!("Binary files {from} and {to} differ\n").as_bytes());
        return Ok(());
    };
    if before == after {
        // A new or removed empty file.
        return Ok(());
    }
    // git ends the name with a tab when it holds a space; `/dev/null` gets none.
    let tab = |side: Option<&Side>| {
        if side.is_some() && path.contains(&b' ') {
            "\t"
        } else {
            ""
        }
    };
    let names = format!("--- {from}{}\n+++ {to}{}\n", tab(old), tab(new));
    patch.extend_from_slice(names.as_bytes());
    hunks(patch, before, after, time)
}

fn hunks(patch: &mut Vec<u8>, before: &[u8], after: &[u8], time: &mut Time) -> Result<()> {
    // Lines end at `\n` only; a `\r` is part of its line.
    let lines = |text| <[u8]>::split_inclusive(text, |byte| *byte == b'\n').collect::<Vec<_>>();
    let (before, after) = (lines(before), lines(after));
    let diff = TextDiff::configure()
        .deadline(time.deadline)
        .diff_slices(&before, &after);
    time.check()?;
    for hunk in diff.unified_diff().context_radius(3).iter_hunks() {
        patch.extend_from_slice(format!("{}\n", hunk.header()).as_bytes());
        for change in hunk.iter_changes() {
            patch.push(match change.tag() {
                ChangeTag::Equal => b' ',
                ChangeTag::Delete => b'-',
                ChangeTag::Insert => b'+',
            });
            let line: &[u8] = change.value();
            patch.extend_from_slice(line);
            if !line.ends_with(b"\n") {
                patch.extend_from_slice(NO_NEWLINE);
            }
        }
    }
    Ok(())
}
