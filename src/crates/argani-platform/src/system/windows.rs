//! Windows is not supported yet. This file only lets the nightly check build the product for
//! Windows, which finds Unix code outside this crate.

use std::fs::{DirBuilder, File, Metadata, OpenOptions};
use std::io;
use std::io::PipeReader;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};

use crate::file::Entry;

pub fn private_directory() -> DirBuilder {
    DirBuilder::new()
}

pub fn private_file(_options: &mut OpenOptions) {}

/// Opens `path` to append, creating it, and fails when it or its folder is a link.
pub fn open_append_unlinked(path: &Path) -> io::Result<File> {
    // shortcut: a link made between this look and the open is followed, until Windows is a target
    // that needs the handle-based form.
    let linked = |path: &Path| {
        path.symlink_metadata()
            .is_ok_and(|found| found.is_symlink())
    };
    if linked(path) || path.parent().is_some_and(linked) {
        return Err(io::Error::other("the path is a link"));
    }
    let mut options = OpenOptions::new();
    options.read(true).append(true).create(true).open(path)
}

pub fn is_private_to_user(_metadata: &Metadata) -> bool {
    false
}

pub fn user_id() -> u32 {
    0
}

pub fn sync_to_disk(file: &File) -> io::Result<()> {
    file.sync_all()
}

pub fn is_network_file_system(_path: &Path) -> io::Result<bool> {
    Ok(false)
}

pub fn shell_command(text: &str) -> Command {
    let mut command = Command::new("cmd");
    command.arg("/C").arg(text);
    command
}

pub fn own_process_group(_command: &mut Command) {}

pub fn terminate_group(_child: &Child) {}

pub fn kill_group(_child: &Child) {}

#[cfg(debug_assertions)]
pub fn kill_this_process() {}

pub fn group_is_alive(_child: &Child) -> bool {
    false
}

pub fn exit_code(status: ExitStatus) -> i32 {
    status.code().unwrap_or(1)
}

pub fn path_bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_encoded_bytes()
}

pub fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    String::from_utf8_lossy(&bytes).into_owned().into()
}

pub fn is_executable(_metadata: &Metadata) -> bool {
    false
}

pub fn open_without_following(path: &Path) -> io::Result<File> {
    File::open(path)
}

pub fn open_within(_root: &Path, _relative: &Path) -> io::Result<Option<Entry>> {
    Err(io::ErrorKind::Unsupported.into())
}

pub fn set_non_blocking(_reader: &PipeReader) -> io::Result<()> {
    Ok(())
}

pub fn pending_bytes(_reader: &PipeReader) -> u64 {
    0
}

pub fn same_file(first: &Path, second: &Path) -> bool {
    matches!((first.canonicalize(), second.canonicalize()), (Ok(first), Ok(second)) if first == second)
}
