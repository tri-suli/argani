//! Operating system access of Argani. Platform-specific code lives only in this crate.

use std::path::Path;

pub mod clock;
pub mod file;
pub mod lock;
pub mod process;
#[cfg_attr(unix, path = "system/unix.rs")]
#[cfg_attr(windows, path = "system/windows.rs")]
mod system;
#[cfg(debug_assertions)]
pub mod test_interface;

/// Whether the file system of this platform compares names without regard to letter case.
pub const PATHS_IGNORE_CASE: bool = cfg!(target_os = "macos");

/// A point where a test can make the process panic. Does nothing in a release build.
#[cfg_attr(
    not(debug_assertions),
    expect(unused_variables, reason = "only the test interface reads it")
)]
pub fn panic_point(name: &str) {
    #[cfg(debug_assertions)]
    test_interface::panic_at(name);
}

/// A file operation that changes the disk; the test interface counts and records them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Operation {
    CreateTemporary,
    Write,
    SyncFile,
    Rename,
    SyncDirectory,
    Append,
    CreateDirectory,
}

/// Called right after every operation succeeded. Does nothing in a release build.
#[cfg_attr(
    not(debug_assertions),
    expect(unused_variables, reason = "only the test interface reads them")
)]
fn completed(operation: Operation, path: &Path) {
    #[cfg(debug_assertions)]
    test_interface::completed(operation, path);
}

/// Used by every binary that links this crate.
#[cfg(all(target_os = "linux", target_env = "musl"))]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;
