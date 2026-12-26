//! The input folder: files that an Agent hands to an action (FR-ARC-009). It lies below a
//! temporary folder that only this user can open.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use argani_platform::file;

use crate::home::{Result, at};

fn folder() -> Result<PathBuf> {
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

/// Reads a file of the input folder and removes it. `None`, with the file kept, when it lies
/// elsewhere or holds more than `limit` bytes.
pub fn take(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    let folder = folder()?;
    let real = path.canonicalize().map_err(at(path))?;
    if !real.starts_with(&folder) {
        return Ok(None);
    }
    let mut content = Vec::new();
    File::open(&real)
        .and_then(|source| source.take(limit + 1).read_to_end(&mut content))
        .map_err(at(path))?;
    if content.len() as u64 > limit {
        return Ok(None);
    }
    fs::remove_file(&real).map_err(at(path))?;
    Ok(Some(content))
}
