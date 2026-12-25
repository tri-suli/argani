//! Windows is not supported yet. This file only lets the nightly check build the product for
//! Windows, which finds Unix code outside this crate.

use std::fs::{DirBuilder, File, OpenOptions};
use std::io;

pub fn private_directory() -> DirBuilder {
    DirBuilder::new()
}

pub fn private_file(_options: &mut OpenOptions) {}

pub fn sync_to_disk(file: &File) -> io::Result<()> {
    file.sync_all()
}
