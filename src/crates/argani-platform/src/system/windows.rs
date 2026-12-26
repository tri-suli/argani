//! Windows is not supported yet. This file only lets the nightly check build the product for
//! Windows, which finds Unix code outside this crate.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;
use std::path::Path;

pub fn private_directory() -> DirBuilder {
    DirBuilder::new()
}

pub fn private_file(_options: &mut OpenOptions) {}

pub fn sync_to_disk(file: &File) -> io::Result<()> {
    file.sync_all()
}

pub fn is_network_file_system(_path: &Path) -> io::Result<bool> {
    Ok(false)
}
