//! Where the snapshot of a project lives, `snapshot.json`, and how the folder is replaced and
//! removed (FR-BRD-021). The caller holds the task lock and the project lock.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use argani_platform::file;
use argani_platform::lock::LockGuard;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::{Error, Result, at, compare::verify, invalid, manifest, parse_versioned};

/// The layout version of `snapshot.json` and `manifest.json`.
pub const SCHEMA_VERSION: u32 = 1;
const MARKER_FILE: &str = "snapshot.json";
const SNAPSHOT_FOLDER: &str = "snapshot";
/// A snapshot on its way out; readers of the project folder ignore it.
const TRASH_PREFIX: &str = ".trash-";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Reserved,
    Ready,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub schema_version: u32,
    /// The code of the task, for example `DOC-3`.
    pub task: String,
    pub work_tree: PathBuf,
    pub revision: u32,
    pub status: Status,
    /// The name of the folder under `tmp/` while the snapshot is being built.
    pub work_dir: Option<String>,
    pub created_at: String,
    pub size_bytes: Option<u64>,
    /// Fields of a later binary, kept when the file is written again (PRD-05 section 10.2).
    #[serde(flatten)]
    pub other: Map<String, Value>,
}

/// The name of a work folder under `tmp/`.
pub(crate) fn work_folder_name(number: u64) -> String {
    format!("{number:016x}")
}

/// A `workDir` of any other form is not followed: the folder it names gets deleted.
fn is_work_folder_name(name: &str) -> bool {
    name.len() == 16
        && name
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn snapshot_folder(project_folder: &Path) -> PathBuf {
    project_folder.join(SNAPSHOT_FOLDER)
}

impl Marker {
    /// `None` when the project has no `snapshot.json`.
    pub fn read(project_folder: &Path) -> Result<Option<Self>> {
        let file = project_folder.join(MARKER_FILE);
        let text = match fs::read(&file) {
            Ok(text) => text,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(at(&file)(error)),
        };
        let mut marker: Self = parse_versioned(&file, Some(text))?;
        marker.work_dir = marker.work_dir.filter(|name| is_work_folder_name(name));
        Ok(Some(marker))
    }

    pub fn write(&self, project_folder: &Path) -> Result<()> {
        let file = project_folder.join(MARKER_FILE);
        refuse_newer(project_folder)?;
        serde_json::to_vec(self)
            .map_err(io::Error::from)
            .and_then(|text| file::write_atomic(&file, &text, true))
            .map_err(at(&file))
    }

    /// Fails with `snapshot-invalid` unless the snapshot of this project can serve `task`.
    pub fn check_usable(project_folder: &Path, task: &str, project_root: &Path) -> Result<()> {
        let marker = Self::read(project_folder)?
            .filter(|marker| marker.task == task && marker.work_tree == project_root)
            .ok_or_else(|| invalid(&project_folder.join(MARKER_FILE)))?;
        match marker.status {
            // Its folder is not built yet.
            Status::Reserved => Err(invalid(&project_folder.join(MARKER_FILE))),
            Status::Ready => verify(&snapshot_folder(project_folder)),
        }
    }
}

/// Moves the finished folder `work` into place and then writes `marker`. The marker on disk must
/// still be the reservation of that task for `work`, so that no reader takes the moment without a
/// folder for damage and no run publishes over the reservation of another.
pub fn publish(
    work: &Path,
    project_folder: &Path,
    marker: &Marker,
    _project_lock: &LockGuard,
) -> Result<()> {
    let reserved = Marker::read(project_folder)?.is_some_and(|found| {
        found.status == Status::Reserved
            && found.task == marker.task
            && found.work_dir.as_deref() == work.file_name().and_then(|name| name.to_str())
    });
    if !reserved {
        return Err(invalid(&project_folder.join(MARKER_FILE)));
    }
    discard(project_folder)?;
    let folder = snapshot_folder(project_folder);
    file::rename_directory(work, &folder).map_err(at(&folder))?;
    marker.write(project_folder)
}

/// Takes the snapshot away. `empty_trash` frees its space after the locks are released.
pub fn remove(project_folder: &Path, _project_lock: &LockGuard) -> Result<()> {
    refuse_newer(project_folder)?;
    discard(project_folder)?;
    let file = project_folder.join(MARKER_FILE);
    match fs::remove_file(&file) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(at(&file)(error)),
        _ => Ok(()),
    }
}

/// What closing `task` has to remove: its `snapshot.json`, if it has the snapshot. Refuses a
/// snapshot of a newer version, so that the caller can stop before its first write. A damaged
/// `snapshot.json` names no task.
pub fn owned_by(project_folder: &Path, task: &str) -> Result<Option<Marker>> {
    let marker = match Marker::read(project_folder) {
        Err(newer @ Error::SchemaNewer { .. }) => return Err(newer),
        found => found.ok().flatten().filter(|marker| marker.task == task),
    };
    if marker.is_some() {
        refuse_newer(project_folder)?;
    }
    Ok(marker)
}

/// A `snapshot.json` or manifest that is only damaged may be replaced or removed.
fn refuse_newer(project_folder: &Path) -> Result<()> {
    let marker = Marker::read(project_folder).map(drop);
    let manifest = manifest::read(&snapshot_folder(project_folder)).map(drop);
    for read in [marker, manifest] {
        if let Err(newer @ Error::SchemaNewer { .. }) = read {
            return Err(newer);
        }
    }
    Ok(())
}

fn discard(project_folder: &Path) -> Result<()> {
    let folder = snapshot_folder(project_folder);
    if fs::symlink_metadata(&folder).is_err() {
        return Ok(());
    }
    file::random_number()
        .and_then(|number| {
            let trash = project_folder.join(format!("{TRASH_PREFIX}{number:016x}"));
            file::rename_directory(&folder, &trash)
        })
        .map_err(at(&folder))
}

/// Deletes what `remove` and `publish` set aside, and what a killed process left of it. Best
/// effort: the next action of the project tries again.
pub fn empty_trash(project_folder: &Path) {
    for entry in fs::read_dir(project_folder).into_iter().flatten().flatten() {
        if entry
            .file_name()
            .as_encoded_bytes()
            .starts_with(TRASH_PREFIX.as_bytes())
        {
            let _ = fs::remove_dir_all(entry.path());
        }
    }
}
