//! The only place that starts external programs (FR-ARC-013). Callers never hold a tiered or leaf
//! lock while a program runs. The runner records nothing: the caller writes the `command` event of
//! a command of the project (FR-BRD-016).

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{self, PipeReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use argani_platform::process;

/// The exit code that reports a passed time limit (KP-97).
const TIME_LIMIT_EXIT_CODE: i32 = 124;
/// How long a group has to end after the first signal before it is ended by force.
const GRACE: Duration = Duration::from_secs(5);
const WATCH_EVERY: Duration = Duration::from_secs(1);
const POLL: Duration = Duration::from_millis(10);
/// How long a copier waits when a pipe is empty.
const COPY_POLL: Duration = Duration::from_millis(1);
/// Only so that output without an end cannot fill the disk or, when it is read, the memory. It is
/// far above what any user of the output keeps.
// shortcut: a handover step is stopped by it too, although only its user may stop one (FR-ARC-013);
// drop the rest of the output instead when handover steps are run.
const MOST_OUTPUT: u64 = 100_000_000;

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
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The exit code as the shell reports it.
    Exited(i32),
    TimedOut,
    /// The caller asked to stop.
    Stopped,
    /// The output passed the safety limit of the disk, so its file is not complete.
    TooMuchOutput,
}

impl Ending {
    /// The exit code of the command; a command that the runner or its caller stopped for another
    /// reason than time has none.
    pub fn exit_code(self) -> Option<i32> {
        match self {
            Ending::Exited(code) => Some(code),
            Ending::TimedOut => Some(TIME_LIMIT_EXIT_CODE),
            Ending::Stopped | Ending::TooMuchOutput => None,
        }
    }
}

/// Output of a program as it wrote it, secrets included. Only this crate can read it, so that it
/// leaves the crate only through redaction (FR-QAS-026), which also comes before any cut (KP-90).
#[derive(Debug)]
pub struct RawOutput(PathBuf);

impl RawOutput {
    #[cfg_attr(
        not(test),
        expect(dead_code, reason = "redaction, not written yet, reads it")
    )]
    pub(crate) fn read(&self) -> io::Result<Vec<u8>> {
        fs::read(&self.0)
    }
}

#[derive(Debug)]
pub struct Outcome {
    pub ending: Ending,
    pub stdout: RawOutput,
    /// `None` when standard error went to `stdout`.
    pub stderr: Option<RawOutput>,
}

/// Runs a program in a process group of its own until it ends, its limit passes, or
/// `should_stop`, asked every second, says so. The whole group is stopped in the last two cases.
/// A process that a program leaves behind after it ended by itself is not stopped, and what it
/// writes later is not kept: writing to the output it inherited fails, which ends most programs. A
/// server that has to live on needs its own output file.
pub fn run(invocation: &Invocation, should_stop: &mut dyn FnMut() -> bool) -> io::Result<Outcome> {
    run_within(invocation, should_stop, MOST_OUTPUT)
}

/// `most` is the number of bytes that each output file gets at most.
fn run_within(
    invocation: &Invocation,
    should_stop: &mut dyn FnMut() -> bool,
    most: u64,
) -> io::Result<Outcome> {
    let (mut child, streams) = start(invocation)?;
    // Set when the program has ended, and when a copier cannot go on.
    let (ended, halt) = (AtomicBool::new(false), AtomicBool::new(false));
    let mut copied: Vec<io::Result<bool>> = streams.iter().map(|_| Ok(true)).collect();
    let (status, cut_short) = thread::scope(|scope| {
        for ((from, to), result) in streams.into_iter().zip(&mut copied) {
            let (ended, halt) = (&ended, &halt);
            scope.spawn(move || *result = copy(from, to, most, ended, halt));
        }
        let cut_short = watch(&mut child, invocation.limit, should_stop, &halt);
        let status = child.wait();
        ended.store(true, Ordering::Release);
        (status, cut_short)
    });
    let mut complete = true;
    for stream in copied {
        complete &= stream?;
    }
    status.map(|status| Outcome {
        ending: match cut_short {
            // What a stopped command still writes does not change why it was stopped.
            Some(ending) => ending,
            None if !complete => Ending::TooMuchOutput,
            None => Ending::Exited(process::exit_code(status)),
        },
        stdout: RawOutput(invocation.stdout.to_owned()),
        stderr: invocation.stderr.map(|path| RawOutput(path.to_owned())),
    })
}

/// Waits for the program, and stops its group when it has to. Returns why it was stopped.
fn watch(
    child: &mut Child,
    limit: Option<Duration>,
    should_stop: &mut dyn FnMut() -> bool,
    halt: &AtomicBool,
) -> Option<Ending> {
    let started = Instant::now();
    let mut watched = started;
    while let Ok(None) = child.try_wait() {
        let mut cut_short = None;
        if limit.is_some_and(|limit| started.elapsed() >= limit) {
            cut_short = Some(Ending::TimedOut);
        } else if halt.load(Ordering::Acquire) {
            cut_short = Some(Ending::TooMuchOutput);
        } else if watched.elapsed() >= WATCH_EVERY {
            watched = Instant::now();
            cut_short = should_stop().then_some(Ending::Stopped);
        }
        if cut_short.is_some() {
            stop(child);
            return cut_short;
        }
        // Real time even under the fake clock, because this waits for another process.
        thread::sleep(POLL);
    }
    None
}

type Stream = (PipeReader, File);

/// Starts the program with a pipe for each output file. Pipes, not the files themselves, so that
/// a program that opens `/dev/stdout` or `/dev/stderr` again cannot overwrite what it wrote.
fn start(invocation: &Invocation) -> io::Result<(Child, Vec<Stream>)> {
    let mut command = match invocation.program {
        Program::Shell(text) => process::shell_command(text),
        Program::Direct(program, arguments) => {
            let mut command = Command::new(program);
            command.args(arguments);
            command
        }
    };
    let piped = |path| {
        File::create(path)
            .and_then(|to| process::output_pipe().map(|(from, end)| ((from, to), end)))
    };
    let (output, output_end) = piped(invocation.stdout)?;
    let mut streams = vec![output];
    let error_end = match invocation.stderr {
        Some(path) => piped(path).map(|(errors, end)| {
            streams.push(errors);
            end
        }),
        None => output_end.try_clone(),
    }?;
    command
        .current_dir(invocation.directory)
        .stdin(Stdio::null())
        .stdout(output_end)
        .stderr(error_end);
    process::spawn(&mut command).map(|child| (child, streams))
}

/// Copies a pipe to its file while the program runs, then what is already in the pipe, so that a
/// process left behind cannot make the runner wait. `false` when the file got only `most` bytes.
/// After a failure the pipe is still emptied, so that the program is not left blocked before it is
/// stopped.
fn copy(
    mut from: PipeReader,
    mut to: File,
    most: u64,
    ended: &AtomicBool,
    halt: &AtomicBool,
) -> io::Result<bool> {
    let mut buffer = vec![0; 64 * 1024];
    let mut kept = 0;
    // The bytes still to read once the program has ended.
    let mut left = None;
    let mut result = Ok(true);
    loop {
        if left.is_none() && ended.load(Ordering::Acquire) {
            left = Some(process::pending_bytes(&from));
        }
        let room = left.map_or(buffer.len() as u64, |left| left.min(buffer.len() as u64));
        match from.read(&mut buffer[..room as usize]) {
            Ok(0) => return result,
            Ok(read) => {
                left = left.map(|left| left - read as u64);
                if matches!(result, Ok(true)) {
                    let fits = (most - kept).min(read as u64);
                    kept += fits;
                    result = to
                        .write_all(&buffer[..fits as usize])
                        .map(|()| fits == read as u64);
                    halt.fetch_or(!matches!(result, Ok(true)), Ordering::Release);
                }
            }
            // Nothing is in the pipe now. After the end of the program the bytes still to read
            // are there, and none left reads as the end of the file.
            Err(_) => thread::sleep(COPY_POLL),
        }
    }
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

#[cfg(test)]
mod tests;
