//! `snapshot/manifest.json` and the hashing of file content.

use std::fmt::Write;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use argani_platform::file::{open_without_following, path_from_bytes};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{Result, invalid};

pub(super) const MANIFEST_FILE: &str = "manifest.json";
/// The folder of the copies.
pub(super) const FILES_FOLDER: &str = "files";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Manifest {
    pub schema_version: u32,
    /// Whether the default ignore patterns apply to this snapshot.
    pub default_ignore: bool,
    pub entries: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Entry {
    #[serde(flatten)]
    pub path: PathName,
    #[serde(flatten)]
    pub content: Content,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub(super) enum Content {
    File {
        executable: bool,
        size: u64,
        sha256: String,
        copied: bool,
    },
    Symlink {
        #[serde(flatten)]
        target: TargetName,
    },
}

/// A path as text, or as hexadecimal bytes when it is not UTF-8.
#[derive(Serialize, Deserialize)]
pub(super) enum PathName {
    #[serde(rename = "path")]
    Text(String),
    #[serde(rename = "pathHex")]
    Hex(String),
}

#[derive(Serialize, Deserialize)]
pub(super) enum TargetName {
    #[serde(rename = "target")]
    Text(String),
    #[serde(rename = "targetHex")]
    Hex(String),
}

impl PathName {
    pub fn new(bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => PathName::Text(text.to_owned()),
            Err(_) => PathName::Hex(hex(bytes)),
        }
    }

    /// `None` when the manifest names something that is not a path inside the project.
    pub fn bytes(&self) -> Option<Vec<u8>> {
        let bytes = match self {
            PathName::Text(text) => text.clone().into_bytes(),
            PathName::Hex(digits) => unhex(digits)?,
        };
        let inside = bytes
            .split(|byte| *byte == b'/')
            .all(|part| !matches!(part, b"" | b"." | b"..") && !part.contains(&0));
        inside.then_some(bytes)
    }
}

impl TargetName {
    pub fn new(bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => TargetName::Text(text.to_owned()),
            Err(_) => TargetName::Hex(hex(bytes)),
        }
    }

    pub fn bytes(&self) -> Option<Vec<u8>> {
        match self {
            TargetName::Text(text) => Some(text.clone().into_bytes()),
            TargetName::Hex(digits) => unhex(digits),
        }
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    let mut digits = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        // Writing into a `String` cannot fail.
        let _ = write!(digits, "{byte:02x}");
    }
    digits
}

fn unhex(digits: &str) -> Option<Vec<u8>> {
    if !digits.len().is_multiple_of(2) || !digits.bytes().all(|digit| digit.is_ascii_hexdigit()) {
        return None;
    }
    (0..digits.len())
        .step_by(2)
        .map(|start| u8::from_str_radix(&digits[start..start + 2], 16).ok())
        .collect()
}

/// Reads through to `source` and counts and hashes what passes.
pub(super) struct Hashing<'a> {
    source: &'a mut dyn Read,
    digest: Sha256,
    pub size: u64,
}

impl<'a> Hashing<'a> {
    pub fn new(source: &'a mut dyn Read) -> Self {
        Self {
            source,
            digest: Sha256::new(),
            size: 0,
        }
    }

    pub fn sha256(self) -> String {
        hex(&self.digest.finalize())
    }
}

impl Read for Hashing<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.source.read(buffer)?;
        self.digest.update(&buffer[..count]);
        self.size += count as u64;
        Ok(count)
    }
}

/// The path of the copy of a recorded file.
pub(super) fn copy_path(snapshot: &Path, path: &[u8]) -> PathBuf {
    snapshot
        .join(FILES_FOLDER)
        .join(path_from_bytes(path.to_vec()))
}

/// A manifest as read: `defaultIgnore` and the entries with the bytes of their paths.
pub(super) type Recorded = (bool, Vec<(Vec<u8>, Content)>);

pub(super) fn read(snapshot: &Path) -> Result<Recorded> {
    let file = snapshot.join(MANIFEST_FILE);
    let parsed = open_without_following(&file)
        .ok()
        .and_then(|open| serde_json::from_reader::<_, Manifest>(io::BufReader::new(open)).ok())
        .filter(|manifest| manifest.schema_version == super::SCHEMA_VERSION);
    let entries = parsed.and_then(|manifest| {
        let entries: Option<Vec<_>> = manifest
            .entries
            .into_iter()
            .map(|entry| Some((entry.path.bytes()?, entry.content)))
            .collect();
        entries.map(|entries| (manifest.default_ignore, entries))
    });
    entries.ok_or_else(|| invalid(&file))
}
