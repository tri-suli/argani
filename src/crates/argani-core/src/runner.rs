//! The only place that starts external programs (FR-ARC-013). Callers never hold a tiered or leaf
//! lock while a program runs.

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use argani_platform::process;

/// The exit code that reports a passed time limit (KP-97).
const TIME_LIMIT_EXIT_CODE: i32 = 124;
/// How long a group has to end after the first signal before it is ended by force.
const GRACE: Duration = Duration::from_secs(5);
const WATCH_EVERY: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(10);

#[derive(Clone, Copy, Debug)]
pub enum Program<'a> {
    /// A command text of the project, run by the system shell.
    Shell(&'a str),
    /// A program with its arguments, without a shell.
    Direct(&'a OsStr, &'a [&'a str]),
}

/// One program to run. It gets the environment of this process and no input.
#[derive(Clone, Copy, Debug)]
pub struct Invocation<'a> {
    pub program: Program<'a>,
    pub directory: &'a Path,
    /// `None` only for a handover step (FR-ARC-013).
    pub limit: Option<Duration>,
    /// The file that gets standard output, and standard error too without `stderr`.
    pub stdout: &'a Path,
    pub stderr: Option<&'a Path>,
    /// Bytes that each file keeps at most. The output is raw: a caller that shows or stores it
    /// masks secrets before it cuts anything (FR-QAS-026).
    pub output_limit: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The exit code as the shell reports it.
    Exited(i32),
    TimedOut,
    /// The caller asked to stop.
    Stopped,
}

impl Ending {
    /// The exit code of the command; a command that its caller stopped has none.
    pub fn exit_code(self) -> Option<i32> {
        match self {
            Ending::Exited(code) => Some(code),
            Ending::TimedOut => Some(TIME_LIMIT_EXIT_CODE),
            Ending::Stopped => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Outcome {
    pub ending: Ending,
    /// An output file was cut to `output_limit`.
    pub truncated: bool,
}

/// Runs a program in a process group of its own until it ends, its limit passes, or
/// `should_stop`, asked every second, says so. The whole group is stopped in the last two cases.
/// A process that a program leaves behind after it ended by itself is not stopped.
pub fn run(invocation: &Invocation, should_stop: &mut dyn FnMut() -> bool) -> io::Result<Outcome> {
    let mut child = start(invocation)?;
    let started = Instant::now();
    let mut watched = started;
    let mut cut_short = None;
    while let Ok(None) = child.try_wait() {
        if invocation
            .limit
            .is_some_and(|limit| started.elapsed() >= limit)
        {
            cut_short = Some(Ending::TimedOut);
        } else if watched.elapsed() >= WATCH_EVERY {
            watched = Instant::now();
            cut_short = should_stop().then_some(Ending::Stopped);
        }
        if cut_short.is_some() {
            stop(&mut child);
            break;
        }
        // Real time even under the fake clock, because this waits for another process.
        thread::sleep(POLL);
    }
    let status = child.wait();
    let truncated = cut_to_limit(invocation)?;
    status.map(|status| Outcome {
        ending: cut_short.unwrap_or_else(|| Ending::Exited(process::exit_code(status))),
        truncated,
    })
}

fn start(invocation: &Invocation) -> io::Result<Child> {
    let mut command = match invocation.program {
        Program::Shell(text) => process::shell_command(text),
        Program::Direct(program, arguments) => {
            let mut command = Command::new(program);
            command.args(arguments);
            command
        }
    };
    // Files instead of pipes: nothing is held in memory, and a process that stays behind
    // cannot make this one wait for the end of its output.
    let stdout = File::create(invocation.stdout)?;
    let stderr = match invocation.stderr {
        Some(path) => File::create(path),
        None => stdout.try_clone(),
    }?;
    command
        .current_dir(invocation.directory)
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    process::spawn(&mut command)
}

fn stop(child: &mut Child) {
    process::terminate_group(child);
    let asked = Instant::now();
    loop {
        // A leader that is not collected keeps its group alive.
        let _ = child.try_wait();
        if !process::group_is_alive(child) {
            return;
        }
        if asked.elapsed() >= GRACE {
            process::kill_group(child);
            return;
        }
        thread::sleep(POLL);
    }
}

fn cut_to_limit(invocation: &Invocation) -> io::Result<bool> {
    let Some(limit) = invocation.output_limit else {
        return Ok(false);
    };
    let mut cut = false;
    for path in [Some(invocation.stdout), invocation.stderr]
        .into_iter()
        .flatten()
    {
        if fs::metadata(path)?.len() > limit {
            let file = OpenOptions::new().write(true).open(path);
            file.and_then(|file| file.set_len(limit))?;
            cut = true;
        }
    }
    Ok(cut)
}

#[cfg(test)]
mod tests;
