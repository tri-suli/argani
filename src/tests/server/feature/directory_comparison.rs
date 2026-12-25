//! The directory comparison of the acceptance tests.

mod common;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};

use common::directory::{Change, Content, changes, copy, snapshot, unexpected};

#[test]
fn content_permissions_and_the_list_of_files_are_compared() {
    let folder = tempfile::tempdir().unwrap();
    let at = |name: &str| folder.path().join(name);
    let mode = |name: &str, mode| {
        fs::set_permissions(at(name), fs::Permissions::from_mode(mode)).unwrap();
    };
    for name in ["content", "permissions", "removed", "same"] {
        fs::write(at(name), "old").unwrap();
    }
    mode("permissions", 0o644);
    symlink("content", at("link")).unwrap();
    let before = snapshot(folder.path());

    assert_eq!(changes(&before, &snapshot(folder.path())), []);
    fs::write(at("content"), "new").unwrap();
    mode("permissions", 0o755);
    fs::remove_file(at("removed")).unwrap();
    fs::remove_file(at("link")).unwrap();
    symlink("same", at("link")).unwrap();
    fs::create_dir(at("built")).unwrap();
    fs::write(at("built/output"), "new").unwrap();
    let found = changes(&before, &snapshot(folder.path()));

    let path = PathBuf::from;
    assert_eq!(
        found,
        [
            Change::Modified(path("content")),
            Change::Modified(path("link")),
            Change::Modified(path("permissions")),
            Change::Removed(path("removed")),
            Change::Added(path("built")),
            Change::Added(path("built/output")),
        ]
    );
    let allowed = ["built", "content", "link", "removed"].map(Path::new);
    assert_eq!(
        unexpected(found, &allowed),
        [Change::Modified(path("permissions"))]
    );
}

#[test]
fn a_copy_keeps_the_permissions_of_folders() {
    let folder = tempfile::tempdir().unwrap();
    let from = folder.path().join("from");
    fs::create_dir_all(from.join("open/closed")).unwrap();
    fs::write(from.join("open/closed/file"), "x").unwrap();
    for (name, mode) in [("", 0o755), ("open", 0o775), ("open/closed", 0o750)] {
        fs::set_permissions(from.join(name), fs::Permissions::from_mode(mode)).unwrap();
    }
    let to = folder.path().join("to");
    copy(&from, &to);
    assert_eq!(changes(&snapshot(&from), &snapshot(&to)), []);
}

#[test]
fn what_is_neither_file_folder_nor_link_is_not_read_as_an_empty_file() {
    let folder = tempfile::tempdir().unwrap();
    let _socket = UnixListener::bind(folder.path().join("socket")).unwrap();
    let found = &snapshot(folder.path())[Path::new("socket")];
    assert_eq!(found.content, Content::Other);
}

#[test]
#[should_panic(expected = "empty")]
fn an_empty_allowed_path_is_refused() {
    unexpected(Vec::new(), &[Path::new("")]);
}
