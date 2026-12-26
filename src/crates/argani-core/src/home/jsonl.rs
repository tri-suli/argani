//! Reading the append-only `.jsonl` files: one damaged line never hides the others.

use std::fs::File;
use std::io::{self, BufRead, BufReader};
use std::path::Path;

use serde::de::DeserializeOwned;

/// The entries of the file and the number of damaged lines that were skipped
/// (`data-line-skipped`). A file that does not exist has none. Empty lines are not damage.
pub(crate) fn read<T: DeserializeOwned>(path: &Path) -> io::Result<(Vec<T>, usize)> {
    let mut entries = Vec::new();
    let mut skipped = 0;
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok((entries, skipped)),
        Err(error) => return Err(error),
    };
    for line in BufReader::new(file).split(b'\n') {
        let line = line?;
        match serde_json::from_slice(&line) {
            Ok(entry) => entries.push(entry),
            Err(_) if line.is_empty() => {}
            Err(_) => skipped += 1,
        }
    }
    Ok((entries, skipped))
}
