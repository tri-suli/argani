//! File functions that need the Unix interface.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};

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

/// Plain `fsync`. `File::sync_all` is `F_FULLFSYNC` on macOS, which is too costly (FR-ARC-007).
pub fn sync_to_disk(file: &File) -> io::Result<()> {
    Ok(rustix::fs::fsync(file)?)
}
