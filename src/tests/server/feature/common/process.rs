//! Running programs from tests: an isolated environment, a time limit, and script stand-ins.

use std::collections::BTreeSet;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::Duration;

use tempfile::TempDir;

/// The longest any program of a test may run.
const TIME_LIMIT: Duration = Duration::from_secs(10);
/// Every process id that `run` started in this test process.
static STARTED: Mutex<BTreeSet<u32>> = Mutex::new(BTreeSet::new());

pub fn was_started(process: u32) -> bool {
    let started = STARTED.lock().unwrap_or_else(PoisonError::into_inner);
    started.contains(&process)
}

/// A temporary `HOME` and `ARGANI_HOME` of one test. The argani home is not created.
pub struct TestHome {
    root: TempDir,
}

impl TestHome {
    pub fn new() -> Self {
        let home = Self {
            root: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(home.home()).unwrap();
        home
    }

    pub fn home(&self) -> PathBuf {
        self.root.path().join("home")
    }

    pub fn product_home(&self) -> PathBuf {
        self.root.path().join("argani-home")
    }

    /// A command that sees nothing of the environment of the developer.
    pub fn command(&self, program: impl AsRef<OsStr>, search_path: &OsStr) -> Command {
        let mut command = Command::new(program);
        command
            .env_clear()
            .env("HOME", self.home())
            .env("ARGANI_HOME", self.product_home())
            .env("PATH", search_path);
        command
    }
}

/// The `PATH` of the test process.
pub fn inherited_path() -> OsString {
    std::env::var_os("PATH").unwrap()
}

/// Writes through a child process: a file this process still holds open for writing can make
/// the execution of it fail with "text file busy" when tests run in parallel.
pub fn write_file(path: &Path, content: &[u8], mode: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat >"$1" && chmod "$2" "$1""#, "sh"])
        .arg(path)
        .arg(mode)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer.stdin.take().unwrap().write_all(content).unwrap();
    assert!(writer.wait().unwrap().success());
}

/// Runs a command with `input` on stdin and returns its process id and output.
pub fn run(command: &mut Command, input: &[u8]) -> Result<(u32, Output), String> {
    run_within(command, input, TIME_LIMIT)
}

/// Like `run`, with its own time limit. The process group is killed when the program ends and when
/// the limit passes, so that nothing stays behind.
pub fn run_within(
    command: &mut Command,
    input: &[u8],
    limit: Duration,
) -> Result<(u32, Output), String> {
    let mut child = command
        .process_group(0)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("cannot start {command:?}: {error}"))?;
    let process = child.id();
    STARTED
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .insert(process);
    let input = input.to_vec();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        if let Some(mut stdin) = child.stdin.take() {
            // A program may end without reading its input.
            let _ = stdin.write_all(&input);
        }
        let _ = sender.send(child.wait_with_output());
    });
    let finished = receiver.recv_timeout(limit);
    // Fails when the group is already empty, which is fine.
    Command::new("/bin/kill")
        .args(["-KILL", "--", &format!("-{process}")])
        .output()
        .map_err(|error| format!("cannot stop {command:?}: {error}"))?;
    let Ok(output) = finished else {
        let late = format!("{command:?} did not end within {limit:?}");
        // A process outside the group may still hold the output open; do not wait for it forever.
        return Err(match receiver.recv_timeout(TIME_LIMIT) {
            Ok(_) => late,
            Err(_) => format!("{late} and its output is still open"),
        });
    };
    let output = output.map_err(|error| format!("cannot wait for {command:?}: {error}"))?;
    Ok((process, output))
}
