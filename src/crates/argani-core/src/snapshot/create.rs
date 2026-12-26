//! Building the copy of a project.

use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use argani_platform::file::{
    self, is_executable, open_without_following, path_bytes, path_from_bytes,
};

use super::manifest::{
    Content, Entry, FILES_FOLDER, Hashing, MANIFEST_FILE, Manifest, PathName, TargetName, copy_path,
};
use super::rules::{Found, has_ignore_file, walk};
use super::{Error, MAXIMUM_FILE_SIZE, MAXIMUM_SIZE, Result, SCHEMA_VERSION, at, patch};

/// Writes `files/` and `manifest.json` into the empty folder `destination`, durably, and returns
/// the size of the copies. On an error `destination` holds a part that must not be published.
pub fn create(project_root: &Path, snapshot_ignore: &[String], destination: &Path) -> Result<u64> {
    let default_ignore = !has_ignore_file(project_root);
    let found = walk(project_root, snapshot_ignore, default_ignore)?;
    check_size(&found)?;

    let files = destination.join(FILES_FOLDER);
    file::create_directory(&files).map_err(at(&files))?;
    let mut folders = BTreeSet::from([destination.to_owned(), files]);
    let mut entries = Vec::with_capacity(found.len());
    let mut size = 0;
    for item in found {
        let (content, copied) =
            record(project_root, &item, destination, &mut folders).map_err(|source| Error::Io {
                file: patch::quoted("", &item.path),
                source,
            })?;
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
) -> io::Result<(Content, u64)> {
    let source = project_root.join(path_from_bytes(item.path.clone()));
    if item.metadata.is_symlink() {
        return std::fs::read_link(source).map(|target| {
            let target = TargetName::new(path_bytes(&target));
            (Content::Symlink { target }, 0)
        });
    }
    open_without_following(&source).and_then(|open| {
        let length = item.metadata.len();
        let copied = length <= MAXIMUM_FILE_SIZE;
        // A file that grows meanwhile is copied only as far as it was counted.
        let limit = if copied { length } else { u64::MAX };
        let mut part = open.take(limit);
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
                executable: is_executable(&item.metadata),
                size,
                sha256: reading.sha256(),
                copied,
            };
            (content, if copied { size } else { 0 })
        })
    })
}

/// Refuses before anything is copied.
fn check_size(found: &[Found]) -> Result<()> {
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
