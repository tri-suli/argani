//! What comes in beside argv: standard input and `--input-file` (FR-ARC-009, FR-ARC-023). It is
//! data only and is never run.

use std::fs::{self, File};
use std::io::{self, IsTerminal, Read};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use argani_platform::file;

/// 1 MiB.
const LIMIT: u64 = 1 << 20;
/// How long a pipe that is not closed is waited for (FR-TEC-007).
const PATIENCE: Duration = Duration::from_secs(2);

pub enum Refusal {
    /// The caller sent something that is not accepted.
    Invalid,
    Io {
        file: PathBuf,
        source: io::Error,
    },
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
        .map_err(at(Path::new("stdin")))?;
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

/// The folder for input files, below a temporary folder that only this user can open.
fn input_folder() -> Result<PathBuf, Refusal> {
    let temporary = std::env::var_os("TMPDIR")
        .filter(|value| !value.is_empty())
        .map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
    let base = temporary.join(format!("argani-{}", file::user_id()));
    file::create_directory(&base).map_err(at(&base))?;
    // A link is not followed: its target could be the folder of somebody else.
    let metadata = fs::symlink_metadata(&base).map_err(at(&base))?;
    if !metadata.is_dir() || !file::is_private_to_user(&metadata) {
        return Err(at(&base)(io::ErrorKind::PermissionDenied.into()));
    }
    let folder = base.join("input");
    file::create_directory(&folder).map_err(at(&folder))?;
    folder.canonicalize().map_err(at(&folder))
}

/// Reads a file of the input folder and removes it.
pub fn input_file(path: &Path) -> Result<Vec<u8>, Refusal> {
    let folder = input_folder()?;
    let real = path.canonicalize().map_err(at(path))?;
    if !real.starts_with(&folder) {
        return Err(Refusal::Invalid);
    }
    let content = limited(File::open(&real).map_err(at(path))?)?;
    fs::remove_file(&real).map_err(at(path))?;
    Ok(content)
}

fn at(path: &Path) -> impl FnOnce(io::Error) -> Refusal {
    let file = path.to_owned();
    move |source| Refusal::Io { file, source }
}
