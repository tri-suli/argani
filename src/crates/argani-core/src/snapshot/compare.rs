//! Comparing a snapshot with the folder of its project.

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::time::{Duration, Instant};

use argani_platform::file::{is_executable, open_without_following, path_bytes, path_from_bytes};

use super::manifest::{self, Content, Hashing, Recorded, copy_path};
use super::patch::{self, Mode, Side, Time, quoted};
use super::rules::walk;
use super::{Error, MAXIMUM_FILE_SIZE, Result, invalid};

/// How far a NUL byte makes a file binary, as in git.
const BINARY_PROBE: u64 = 8000;

/// The unified diff between the snapshot and the project. A recorded path is always compared;
/// the ignore rules only decide about new files.
pub fn diff(
    snapshot: &Path,
    project_root: &Path,
    snapshot_ignore: &[String],
    limit: Duration,
) -> Result<Vec<u8>> {
    let deadline = Instant::now() + limit;
    let mut expired = || Instant::now() >= deadline;
    let time = Time {
        deadline,
        expired: &mut expired,
    };
    compare(snapshot, project_root, snapshot_ignore, time)
}

pub(super) fn compare(
    snapshot: &Path,
    project_root: &Path,
    snapshot_ignore: &[String],
    mut time: Time,
) -> Result<Vec<u8>> {
    let (default_ignore, entries) = read_checked(snapshot)?;
    let mut paths: BTreeMap<Vec<u8>, Option<Content>> =
        walk(project_root, snapshot_ignore, default_ignore)?
            .into_iter()
            .map(|found| (found.path, None))
            .collect();
    paths.extend(
        entries
            .into_iter()
            .map(|(path, content)| (path, Some(content))),
    );

    let mut patch = Vec::new();
    for (path, recorded) in paths {
        time.check()?;
        let old = recorded
            .map(|content| old_side(snapshot, &path, content, &mut time))
            .transpose()?;
        let new = new_side(project_root, &path, &mut time)?;
        patch::write(&mut patch, &path, old.as_ref(), new.as_ref(), &mut time)?;
    }
    Ok(patch)
}

/// Checks that every copy of a snapshot is there with its size and hash (FR-BRD-021).
pub fn verify(snapshot: &Path) -> Result<()> {
    let (_, entries) = read_checked(snapshot)?;
    let mut never = || false;
    let mut time = Time {
        deadline: Instant::now(),
        expired: &mut never,
    };
    for (path, content) in entries {
        old_side(snapshot, &path, content, &mut time)?;
    }
    Ok(())
}

/// The manifest, after the size of every copy is checked against it.
fn read_checked(snapshot: &Path) -> Result<Recorded> {
    let (default_ignore, entries) = manifest::read(snapshot)?;
    for (path, content) in &entries {
        if let Content::File {
            size, copied: true, ..
        } = content
        {
            let copy = copy_path(snapshot, path);
            let whole = fs::symlink_metadata(&copy)
                .is_ok_and(|found| found.is_file() && found.len() == *size);
            if !whole {
                return Err(invalid(&copy));
            }
        }
    }
    Ok((default_ignore, entries))
}

fn old_side(snapshot: &Path, path: &[u8], recorded: Content, time: &mut Time) -> Result<Side> {
    match recorded {
        Content::Symlink { target } => {
            let target = target
                .bytes()
                .ok_or_else(|| invalid(&snapshot.join(manifest::MANIFEST_FILE)))?;
            Ok(link_side(target))
        }
        Content::File {
            executable,
            sha256,
            copied,
            ..
        } => {
            let mut content = None;
            if copied {
                let copy = copy_path(snapshot, path);
                let damaged = |_| invalid(&copy);
                let mut open = open_without_following(&copy).map_err(damaged)?;
                let read = load(&mut open, time, &damaged)?;
                if read.0 != sha256 {
                    return Err(invalid(&copy));
                }
                content = read.1;
            }
            Ok(Side {
                mode: Mode::of_file(executable),
                sha256,
                content,
            })
        }
    }
}

/// `None` when the project has no file or link at this path any more.
fn new_side(project_root: &Path, path: &[u8], time: &mut Time) -> Result<Option<Side>> {
    let failed = |source| Error::Io {
        file: quoted("", path),
        source,
    };
    let full = project_root.join(path_from_bytes(path.to_vec()));
    // A folder on the way that became a link leads out of the project: the file is gone.
    let folders = path.iter().filter(|byte| **byte == b'/').count();
    let reachable = full
        .ancestors()
        .skip(1)
        .take(folders)
        .all(|folder| fs::symlink_metadata(folder).map_or(true, |found| found.is_dir()));
    if !reachable {
        return Ok(None);
    }
    let metadata = match fs::symlink_metadata(&full) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(failed(error)),
    };
    if metadata.is_symlink() {
        return fs::read_link(&full)
            .map(|target| Some(link_side(path_bytes(&target).to_vec())))
            .map_err(failed);
    }
    if !metadata.is_file() {
        return Ok(None);
    }
    let mut open = open_without_following(&full).map_err(failed)?;
    let (sha256, content) = load(&mut open, time, &failed)?;
    Ok(Some(Side {
        mode: Mode::of_file(is_executable(&metadata)),
        sha256,
        content,
    }))
}

fn link_side(target: Vec<u8>) -> Side {
    let mut text = target.as_slice();
    let mut hashing = Hashing::new(&mut text);
    // Reading from memory cannot fail.
    let _ = io::copy(&mut hashing, &mut io::sink());
    let sha256 = hashing.sha256();
    Side {
        mode: Mode::Symlink,
        sha256,
        content: Some(target),
    }
}

/// The hash of a file, and its content when it can appear in a diff. A binary or large file is
/// never held in memory.
pub(super) fn load(
    source: &mut dyn Read,
    time: &mut Time,
    failed: &dyn Fn(io::Error) -> Error,
) -> Result<(String, Option<Vec<u8>>)> {
    let mut reading = Hashing::new(source);
    let mut content = Some(Vec::new());
    let mut chunk = vec![0; 64 * 1024];
    loop {
        let start = reading.size;
        let count = reading.read(&mut chunk).map_err(failed)?;
        if count == 0 {
            return Ok((reading.sha256(), content));
        }
        time.check()?;
        let probed = BINARY_PROBE.saturating_sub(start).min(count as u64) as usize;
        if reading.size > MAXIMUM_FILE_SIZE || chunk[..probed].contains(&0) {
            content = None;
        }
        if let Some(content) = &mut content {
            content.extend_from_slice(&chunk[..count]);
        }
    }
}
