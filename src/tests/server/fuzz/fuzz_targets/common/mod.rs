//! What the targets share. A panic, a call over 1 second, and more than 512 MB are findings of
//! libFuzzer itself; the property added here is that reading the same input twice gives the same
//! outcome.

// Each target compiles this module and uses a part of it.
#![allow(dead_code)]

pub mod artifact;

use std::fmt::Debug;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use argani_core::home::{ArganiHome, Project, parse_project};

/// A folder of this process, emptied when it starts, so that two runs of a target do not share files.
/// A saved input reaches it through a relative path.
pub fn scratch(target: &str) -> &'static Path {
    static FOLDER: OnceLock<PathBuf> = OnceLock::new();
    FOLDER.get_or_init(|| {
        // In memory where the system offers it: the second that one input may take is wall time.
        let memory = Path::new("/dev/shm");
        let base = if memory.is_dir() {
            memory.to_owned()
        } else {
            std::env::temp_dir()
        };
        let folder = base
            .join("argani-fuzz")
            .join(format!("{target}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).expect("the scratch folder can be made");
        folder
    })
}

pub fn write(path: &Path, content: &[u8]) {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder).expect("the scratch folder can be written");
    }
    fs::write(path, content).expect("the scratch folder can be written");
}

/// An Argani home in the scratch folder of `target`.
pub fn home(target: &str) -> ArganiHome {
    let root = scratch(target).join("home");
    ArganiHome::locate(Some(root.as_os_str()), None).expect("an absolute path names a home")
}

pub fn project() -> Project {
    let content = br#"{"schemaVersion":1,"name":"web","prefix":"WEB","paths":["/work/web"],"verifyCommand":"npm test"}"#;
    parse_project(content, "web", Path::new("/home/ana/.argani"), false)
        .expect("the fixed configuration is valid")
}

pub fn repeatable<T: Debug>(read: impl Fn() -> T) {
    assert_eq!(format!("{:?}", read()), format!("{:?}", read()));
}
