//! File functions that need the Unix interface.

use std::ffi::OsString;
use std::fs::{DirBuilder, File, Metadata, OpenOptions};
use std::io;
use std::io::PipeReader;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus};

use rustix::fs::{AtFlags, FileType, Mode, OFlags, fcntl_setfl, openat, readlinkat, statat};
use rustix::io::Errno;
use rustix::process::{Pid, Signal};

use crate::file::Entry;

/// A builder for folders that only their owner can open.
pub fn private_directory() -> DirBuilder {
    let mut builder = DirBuilder::new();
    builder.mode(0o700);
    builder
}

/// Files created with these options can only be read and written by their owner.
pub fn private_file(options: &mut OpenOptions) {
    options.mode(0o600);
}

/// Opens `path` to append, creating it, and fails when it or its folder is a link. The file is
/// opened below the folder that was checked, so nothing can be swapped in between.
pub fn open_append_unlinked(path: &Path) -> io::Result<File> {
    use rustix::fs::open;

    let (Some(folder), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let folder = open(folder, flags, Mode::empty())?;
    let flags = OFlags::RDWR | OFlags::APPEND | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    Ok(openat(folder, name, flags, Mode::from_raw_mode(0o666))?.into())
}

/// Whether the owner is this user and nobody else has any right.
pub fn is_private_to_user(metadata: &Metadata) -> bool {
    metadata.uid() == user_id() && metadata.mode() & 0o077 == 0
}

/// The number of the account that runs this process.
pub fn user_id() -> u32 {
    #[cfg(debug_assertions)]
    if let Some(number) = crate::test_interface::user_id() {
        return number;
    }
    rustix::process::getuid().as_raw()
}

/// Plain `fsync`. `File::sync_all` is `F_FULLFSYNC` on macOS, which is too costly (FR-ARC-007).
pub fn sync_to_disk(file: &File) -> io::Result<()> {
    Ok(rustix::fs::fsync(file)?)
}

/// Whether `path` is on a network or FUSE file system, by the type that `statfs` reports.
#[cfg(target_os = "linux")]
pub fn is_network_file_system(path: &Path) -> io::Result<bool> {
    /// NFS, SMB, SMB2, CIFS, and FUSE.
    const MAGIC: [u32; 5] = [0x6969, 0x517B, 0xFE53_4D42, 0xFF53_4D42, 0x6573_5546];
    Ok(MAGIC.contains(&file_system_type(path)?))
}

#[cfg(target_os = "linux")]
fn file_system_type(path: &Path) -> io::Result<u32> {
    #[cfg(debug_assertions)]
    {
        crate::test_interface::accessed("statfs", &path.to_string_lossy(), None);
        match crate::test_interface::file_system().as_deref() {
            Some("nfs") => return Ok(0x6969),
            Some("ext4") => return Ok(0xEF53),
            Some("unknown") => return Ok(0x1234_5678),
            Some(_) => return Err(io::ErrorKind::Unsupported.into()),
            None => {}
        }
    }
    // The width of the field differs between architectures; every magic number fits 32 bits.
    Ok(rustix::fs::statfs(path)?.f_type as u32)
}

/// Whether `path` is on a network or FUSE file system, by the type name that `statfs` reports.
#[cfg(not(target_os = "linux"))]
pub fn is_network_file_system(path: &Path) -> io::Result<bool> {
    #[cfg(debug_assertions)]
    {
        crate::test_interface::accessed("statfs", &path.to_string_lossy(), None);
        match crate::test_interface::file_system().as_deref() {
            Some("failure") => return Err(io::ErrorKind::Unsupported.into()),
            Some(kind) => return Ok(kind == "nfs"),
            None => {}
        }
    }
    let name: Vec<u8> = rustix::fs::statfs(path)?
        .f_fstypename
        .iter()
        .take_while(|c| **c != 0)
        .map(|c| *c as u8)
        .collect();
    let name = String::from_utf8_lossy(&name);
    Ok(["nfs", "smbfs", "afpfs", "webdav"].contains(&&*name) || name.contains("fuse"))
}

/// The system shell, never `$SHELL` of the user, running a command text of a project.
pub fn shell_command(text: &str) -> Command {
    let mut command = Command::new("/bin/sh");
    command.arg("-c").arg(text);
    command
}

/// Makes the child the leader of a process group of its own.
pub fn own_process_group(command: &mut Command) {
    command.process_group(0);
}

/// Asks every process of the group that `child` leads to end.
pub fn terminate_group(child: &Child) {
    // Fails when the group is already empty, which is what is wanted.
    let _ = rustix::process::kill_process_group(Pid::from_child(child), Signal::TERM);
}

/// Ends every process of the group that `child` leads.
pub fn kill_group(child: &Child) {
    let _ = rustix::process::kill_process_group(Pid::from_child(child), Signal::KILL);
}

/// Ends this process at once, as the kill of another process would: without a core dump.
#[cfg(debug_assertions)]
pub fn kill_this_process() {
    let _ = rustix::process::kill_process(rustix::process::getpid(), Signal::KILL);
}

pub fn group_is_alive(child: &Child) -> bool {
    rustix::process::test_kill_process_group(Pid::from_child(child)).is_ok()
}

/// The exit code as a shell reports it: 128 plus the signal for a process that a signal ended.
pub fn exit_code(status: ExitStatus) -> i32 {
    status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or_default())
}

pub fn path_bytes(path: &Path) -> &[u8] {
    path.as_os_str().as_bytes()
}

pub fn path_from_bytes(bytes: Vec<u8>) -> PathBuf {
    OsString::from_vec(bytes).into()
}

/// The execute bit of the owner, as git reads it.
pub fn is_executable(metadata: &Metadata) -> bool {
    metadata.permissions().mode() & 0o100 != 0
}

/// Opens a file for reading; fails on a symbolic link and does not wait on a pipe.
pub fn open_without_following(path: &Path) -> io::Result<File> {
    let flags = (OFlags::NOFOLLOW | OFlags::NONBLOCK).bits();
    OpenOptions::new()
        .read(true)
        .custom_flags(flags as i32)
        .open(path)
}

/// Opens `relative` below `root` one part at a time and follows no link on the way, so that a
/// folder swapped for a link cannot lead out of `root`. `None` when nothing is there, also when
/// a folder on the way is not a real folder any more.
pub fn open_within(root: &Path, relative: &Path) -> io::Result<Option<Entry>> {
    let folder = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
    let mut at = rustix::fs::open(root, folder, Mode::empty())?;
    let mut parts = relative.iter().peekable();
    while let Some(part) = parts.next() {
        if parts.peek().is_some() {
            at = match openat(&at, part, folder | OFlags::NOFOLLOW, Mode::empty()) {
                Ok(next) => next,
                Err(Errno::NOENT | Errno::NOTDIR | Errno::LOOP) => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            continue;
        }
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        return match openat(&at, part, flags, Mode::empty()) {
            Ok(open) => {
                let open = File::from(open);
                let found = open.metadata()?;
                Ok(Some(if found.is_file() {
                    Entry::File(open, found)
                } else {
                    Entry::Other
                }))
            }
            // A link.
            Err(Errno::LOOP | Errno::MLINK) => {
                let target = readlinkat(&at, part, Vec::new())?;
                Ok(Some(Entry::Link(path_from_bytes(target.into_bytes()))))
            }
            Err(Errno::NOENT) => Ok(None),
            // A socket.
            Err(Errno::NXIO | Errno::OPNOTSUPP) => Ok(Some(Entry::Other)),
            // A folder or a pipe that may not be opened is still no file.
            Err(Errno::ACCESS)
                if statat(&at, part, AtFlags::SYMLINK_NOFOLLOW).is_ok_and(|found| {
                    FileType::from_raw_mode(found.st_mode) != FileType::RegularFile
                }) =>
            {
                Ok(Some(Entry::Other))
            }
            Err(error) => Err(error.into()),
        };
    }
    Ok(Some(Entry::Other))
}

pub fn set_non_blocking(reader: &PipeReader) -> io::Result<()> {
    Ok(fcntl_setfl(reader, OFlags::NONBLOCK)?)
}

/// The bytes that are in the pipe now.
pub fn pending_bytes(reader: &PipeReader) -> u64 {
    rustix::io::ioctl_fionread(reader).unwrap_or(0)
}

/// Whether two paths name the same file or folder, however they are spelled.
pub fn same_file(first: &Path, second: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let identity = |path| std::fs::metadata(path).map(|found| (found.dev(), found.ino()));
    matches!((identity(first), identity(second)), (Ok(first), Ok(second)) if first == second)
}
