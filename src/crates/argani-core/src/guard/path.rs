//! A target path resolved as the kernel does it, before the guard compares it (FR-HOK-002).

use std::collections::VecDeque;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The link limit of Linux for one path.
const MOST_LINKS: u32 = 40;

/// The real form of `path`, taken below `base` when it is relative. Components are resolved from
/// the left, so that `..` applies to the target of a link and not to its name. Parts that do not
/// exist yet are kept as written.
pub(crate) fn resolve(base: &Path, path: &Path) -> io::Result<PathBuf> {
    let mut pending: VecDeque<OsString> = VecDeque::new();
    let mut resolved = PathBuf::from("/");
    push_front(&mut pending, &base.join(path));
    let mut links = 0;
    while let Some(part) = pending.pop_front() {
        if part == "/" {
            resolved = PathBuf::from("/");
        } else if part == ".." {
            resolved.pop();
        } else if part != "." {
            let next = resolved.join(&part);
            match fs::symlink_metadata(&next) {
                Ok(found) if found.is_symlink() => {
                    links += 1;
                    if links > MOST_LINKS {
                        return Err(io::Error::other("too many levels of symbolic links"));
                    }
                    push_front(&mut pending, &fs::read_link(&next)?); // coverage: excluded - needs a link that can be seen but not read, such as one in `/proc` of another user
                }
                Ok(_) => resolved = next,
                Err(error) if error.kind() == io::ErrorKind::NotFound => resolved = next,
                Err(error) => return Err(error),
            }
        }
    }
    Ok(resolved)
}

/// The part of `path` below `root`, also when an ancestor of `path` is `root` under another
/// name, as on a file system that ignores letter case or normalizes names.
pub(super) fn below(root: &Path, path: &Path) -> Option<PathBuf> {
    let ancestor = if path.starts_with(root) {
        root
    } else {
        path.ancestors()
            .find(|ancestor| argani_platform::file::same_file(ancestor, root))?
    };
    path.strip_prefix(ancestor).ok().map(Path::to_owned)
}

/// Whether `folder` has an entry that is written exactly `name`.
pub(super) fn is_listed(folder: &Path, name: &str) -> bool {
    fs::read_dir(folder)
        .is_ok_and(|entries| entries.flatten().any(|entry| entry.file_name() == name))
}

fn push_front(pending: &mut VecDeque<OsString>, path: &Path) {
    for part in path.components().rev() {
        pending.push_front(part.as_os_str().to_owned());
    }
}
