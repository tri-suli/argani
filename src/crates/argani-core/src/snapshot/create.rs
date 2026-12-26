//! Building the copy of a project.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use argani_platform::file::{
    self, Entry as Opened, is_executable, open_within, path_bytes, path_from_bytes,
};

use super::manifest::{
    Content, Entry, FILES_FOLDER, Hashing, MANIFEST_FILE, Manifest, PathName, TargetName, copy_path,
};
use super::rules::{Found, has_ignore_file, walk};
use super::{Error, MAXIMUM_FILE_SIZE, MAXIMUM_SIZE, Result, SCHEMA_VERSION, at, patch};

/// Writes `files/` and `manifest.json` into the empty folder `destination`, durably, and returns
/// the size of the copies. On an error `destination` holds a part that must not be published.
/// `should_stop` is asked before each entry and each block read; `true` ends with an error.
// shortcut: one fsync after the other; sync in parallel when a snapshot of many files is too slow.
pub fn create(
    project_root: &Path,
    snapshot_ignore: &[String],
    destination: &Path,
    should_stop: &mut dyn FnMut() -> bool,
) -> Result<u64> {
    let default_ignore = !has_ignore_file(project_root)?;
    let found = walk(
        project_root,
        snapshot_ignore,
        default_ignore,
        &|_| false,
        &mut || {
            if should_stop() {
                Err(at(project_root)(stopped()))
            } else {
                Ok(())
            }
        },
    )?;
    copy(
        project_root,
        found,
        default_ignore,
        destination,
        should_stop,
    )
}

fn stopped() -> io::Error {
    io::Error::other("the copy was told to stop")
}

/// Asks `should_stop` before each block, so that a large file does not delay the answer.
struct Stoppable<'a, R> {
    source: R,
    should_stop: &'a mut dyn FnMut() -> bool,
}

impl<R: Read> Read for Stoppable<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        if (self.should_stop)() {
            return Err(stopped());
        }
        self.source.read(buffer)
    }
}

/// Copies what was listed. A file that is gone by now is left out.
pub(super) fn copy(
    project_root: &Path,
    found: Vec<Found>,
    default_ignore: bool,
    destination: &Path,
    should_stop: &mut dyn FnMut() -> bool,
) -> Result<u64> {
    check_size(&found)?;

    let files = destination.join(FILES_FOLDER);
    file::create_directory(&files).map_err(at(&files))?;
    let mut folders = BTreeSet::from([destination.to_owned(), files]);
    let mut entries = Vec::with_capacity(found.len());
    let mut size = 0;
    for item in found {
        let recorded = record(project_root, &item, destination, &mut folders, should_stop)
            .map_err(|source| Error::Io {
                file: patch::quoted("", &item.path),
                source,
            })?;
        let Some((content, copied)) = recorded else {
            continue;
        };
        size += copied;
        entries.push(Entry {
            path: PathName::new(&item.path),
            content,
        });
    }
    let manifest = Manifest {
        schema_version: SCHEMA_VERSION,
        default_ignore,
        entries,
    };
    let file = destination.join(MANIFEST_FILE);
    serde_json::to_vec(&manifest)
        .map_err(io::Error::from)
        .and_then(|text| file::create_file(&file, &mut text.as_slice()))
        .map_err(at(&file))
        // A folder is durable before the folder that holds it.
        .and_then(|()| {
            folders
                .iter()
                .rev()
                .try_for_each(|folder| file::sync_directory(folder).map_err(at(folder)))
        })
        .map(|()| size)
}

/// Copies one file or link and returns its entry and the bytes that its copy takes.
fn record(
    project_root: &Path,
    item: &Found,
    destination: &Path,
    folders: &mut BTreeSet<PathBuf>,
    should_stop: &mut dyn FnMut() -> bool,
) -> io::Result<Option<(Content, u64)>> {
    // Also for links, which are not read.
    if should_stop() {
        return Err(stopped());
    }
    let relative = path_from_bytes(item.path.clone());
    let (open, metadata) = match open_within(project_root, &relative)? {
        Some(Opened::File(open, metadata)) => (open, metadata),
        Some(Opened::Link(target)) => {
            let target = TargetName::new(path_bytes(&target));
            return Ok(Some((Content::Symlink { target }, 0)));
        }
        Some(Opened::Other) | None => return Ok(None),
    };
    // The listed size is what the total was counted with: a file that grows meanwhile is copied
    // only as far as that.
    let length = if item.metadata.is_file() {
        item.metadata.len()
    } else {
        metadata.len()
    };
    let copied = length <= MAXIMUM_FILE_SIZE;
    let mut part = Stoppable {
        source: open.take(if copied { length } else { u64::MAX }),
        should_stop,
    };
    let mut reading = Hashing::new(&mut part);
    let written = if copied {
        let copy = copy_path(destination, &item.path);
        create_parents(&copy, destination, folders)
            .and_then(|()| file::create_file(&copy, &mut reading))
    } else {
        io::copy(&mut reading, &mut io::sink()).map(drop)
    };
    written.map(|()| {
        let size = reading.size;
        let content = Content::File {
            executable: is_executable(&metadata),
            size,
            sha256: reading.sha256(),
            copied,
        };
        Some((content, if copied { size } else { 0 }))
    })
}

/// Refuses before anything is copied.
pub(super) fn check_size(found: &[Found]) -> Result<()> {
    let mut copied: Vec<&Found> = found
        .iter()
        .filter(|item| item.metadata.is_file() && item.metadata.len() <= MAXIMUM_FILE_SIZE)
        .collect();
    let size: u64 = copied.iter().map(|item| item.metadata.len()).sum();
    if size <= MAXIMUM_SIZE {
        return Ok(());
    }
    copied.sort_by_key(|item| Reverse(item.metadata.len()));
    let largest = copied
        .iter()
        .take(3)
        .map(|item| (patch::quoted("", &item.path), item.metadata.len()))
        .collect();
    Err(Error::TooLarge { size, largest })
}

fn create_parents(
    copy: &Path,
    destination: &Path,
    folders: &mut BTreeSet<PathBuf>,
) -> io::Result<()> {
    let missing: Vec<&Path> = copy
        .ancestors()
        .skip(1)
        .take_while(|folder| *folder != destination && !folders.contains(*folder))
        .collect();
    let created = missing
        .first()
        .map_or(Ok(()), |parent| file::create_directory(parent));
    folders.extend(missing.into_iter().map(Path::to_owned));
    created
}
