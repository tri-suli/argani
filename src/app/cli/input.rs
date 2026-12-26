//! What comes in beside argv: standard input and `--input-file` (FR-ARC-009, FR-ARC-023). It is
//! data only and is never run.

use std::io::{self, IsTerminal, Read};
use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use argani_core::{home, input};

/// 1 MiB.
const LIMIT: u64 = 1 << 20;
/// How long a pipe that is not closed is waited for (FR-TEC-007).
const PATIENCE: Duration = Duration::from_secs(2);

pub enum Refusal {
    /// The caller sent something that is not accepted.
    Invalid,
    Failed(home::Error),
}

/// All of standard input; nothing from a terminal.
pub fn standard_input() -> Result<Vec<u8>, Refusal> {
    if io::stdin().is_terminal() {
        return Ok(Vec::new());
    }
    let (sender, receiver) = mpsc::channel();
    // Left behind when it waits too long: the process ends right after.
    thread::spawn(move || sender.send(limited(io::stdin().lock())));
    receiver
        .recv_timeout(PATIENCE)
        .map_err(|_| Refusal::Invalid)?
}

fn limited(source: impl Read) -> Result<Vec<u8>, Refusal> {
    let mut content = Vec::new();
    source
        .take(LIMIT + 1)
        .read_to_end(&mut content)
        .map_err(|source| {
            Refusal::Failed(home::Error::Io {
                path: "stdin".into(),
                source,
            })
        })?;
    (content.len() as u64 <= LIMIT)
        .then_some(content)
        .ok_or(Refusal::Invalid)
}

/// The text of `bytes` without the line break that a heredoc adds; `None` when it is not UTF-8.
pub fn text(bytes: Vec<u8>) -> Option<String> {
    let mut text = String::from_utf8(bytes).ok()?;
    if text.ends_with('\n') {
        text.pop();
    }
    Some(text)
}

/// Reads a file of the input folder and removes it.
pub fn input_file(path: &Path) -> Result<Vec<u8>, Refusal> {
    input::take(path, LIMIT)
        .map_err(Refusal::Failed)?
        .ok_or(Refusal::Invalid)
}
