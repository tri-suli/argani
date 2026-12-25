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
pub fn run(invocation: &Invocation, mut should_stop: impl FnMut() -> bool) -> io::Result<Outcome> {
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
mod tests {
    use std::fs;
    use std::io;
    use std::path::{Path, PathBuf};
    use std::process::Command;
    use std::sync::mpsc;
    use std::thread;

    use super::*;

    struct Folder(tempfile::TempDir);

    impl Folder {
        fn new() -> io::Result<Self> {
            tempfile::tempdir().map(Self)
        }

        fn path(&self, name: &str) -> PathBuf {
            self.0.path().join(name)
        }

        fn run(
            &self,
            program: Program,
            limit: Option<Duration>,
            should_stop: impl FnMut() -> bool,
        ) -> io::Result<Outcome> {
            let stdout = self.path("output");
            let invocation = Invocation {
                program,
                directory: self.0.path(),
                limit,
                stdout: &stdout,
                stderr: None,
                output_limit: None,
            };
            run(&invocation, should_stop)
        }

        fn output(&self) -> io::Result<String> {
            fs::read_to_string(self.path("output"))
        }
    }

    /// Ends when no process holds the named pipe for writing any more.
    fn pipe_closed(pipe: &Path) -> mpsc::Receiver<()> {
        assert!(
            Command::new("mkfifo")
                .arg(pipe)
                .status()
                .is_ok_and(|s| s.success())
        );
        let (sender, receiver) = mpsc::channel();
        let pipe = pipe.to_owned();
        thread::spawn(move || fs::read(pipe).map(|_| sender.send(())));
        receiver
    }

    /// A shell that leaves a child holding the pipe, says so, and then never ends by itself.
    const HANGS: &str = "exec 3>pipe; sleep 600 & echo started; : >ready; wait";
    /// Only so that a broken runner fails the test instead of hanging it.
    const GUARD: Duration = Duration::from_secs(60);

    #[test]
    fn runs_a_command_of_the_project_in_the_given_folder_with_the_system_shell() -> io::Result<()> {
        let folder = Folder::new()?;

        let outcome = folder.run(
            Program::Shell("echo one; echo two >&2; : >made; exit 3"),
            None,
            || false,
        )?;

        assert_eq!(outcome.ending, Ending::Exited(3));
        assert_eq!(outcome.ending.exit_code(), Some(3));
        assert!(!outcome.truncated);
        assert_eq!(folder.output()?, "one\ntwo\n");
        assert!(folder.path("made").exists());
        Ok(())
    }

    #[test]
    fn keeps_standard_error_apart_and_gives_no_input() -> io::Result<()> {
        let folder = Folder::new()?;
        let (stdout, stderr) = (folder.path("output"), folder.path("errors"));
        let invocation = Invocation {
            program: Program::Shell("cat; echo one; echo two >&2"),
            directory: folder.0.path(),
            limit: None,
            stdout: &stdout,
            stderr: Some(&stderr),
            output_limit: None,
        };

        run(&invocation, || false)?;

        assert_eq!(fs::read_to_string(stdout)?, "one\n");
        assert_eq!(fs::read_to_string(stderr)?, "two\n");
        Ok(())
    }

    #[test]
    fn runs_a_program_with_arguments_without_a_shell() -> io::Result<()> {
        let folder = Folder::new()?;

        let outcome = folder.run(
            Program::Direct("echo".as_ref(), &["$HOME;", "x"]),
            None,
            || false,
        )?;

        assert_eq!(outcome.ending, Ending::Exited(0));
        assert_eq!(folder.output()?, "$HOME; x\n");
        Ok(())
    }

    #[test]
    fn records_the_exit_code_of_the_shell_as_it_is() -> io::Result<()> {
        let folder = Folder::new()?;

        let missing = folder.run(Program::Shell("argani-no-such-program"), None, || false)?;
        let killed = folder.run(Program::Shell("kill -KILL $$"), None, || false)?;

        assert_eq!(missing.ending.exit_code(), Some(127));
        assert_eq!(killed.ending.exit_code(), Some(137));
        Ok(())
    }

    #[test]
    fn keeps_no_more_output_than_the_limit() -> io::Result<()> {
        let folder = Folder::new()?;
        let (stdout, stderr) = (folder.path("output"), folder.path("errors"));
        let mut invocation = Invocation {
            program: Program::Shell("printf 123456; printf ab >&2"),
            directory: folder.0.path(),
            limit: None,
            stdout: &stdout,
            stderr: Some(&stderr),
            output_limit: Some(4),
        };

        assert!(run(&invocation, || false)?.truncated);
        assert_eq!(fs::read_to_string(&stdout)?, "1234");
        assert_eq!(fs::read_to_string(&stderr)?, "ab");

        invocation.program = Program::Shell("printf 12; printf abcdef >&2");
        assert!(run(&invocation, || false)?.truncated);
        assert_eq!(fs::read_to_string(&stderr)?, "abcd");
        Ok(())
    }

    #[test]
    fn reports_what_it_cannot_start_or_write() -> io::Result<()> {
        let folder = Folder::new()?;
        let taken = folder.path("");
        let output = folder.path("output");
        let mut invocation = Invocation {
            program: Program::Direct("argani-no-such-program".as_ref(), &[]),
            directory: folder.0.path(),
            limit: None,
            stdout: &output,
            stderr: None,
            output_limit: None,
        };
        assert!(run(&invocation, || false).is_err());

        invocation.stderr = Some(&taken);
        assert!(run(&invocation, || false).is_err());
        invocation.stdout = &taken;
        assert!(run(&invocation, || false).is_err());
        Ok(())
    }

    #[test]
    fn reports_an_output_file_that_the_command_removed() -> io::Result<()> {
        let folder = Folder::new()?;
        let stdout = folder.path("output");
        let invocation = Invocation {
            program: Program::Shell("rm output"),
            directory: folder.0.path(),
            limit: None,
            stdout: &stdout,
            stderr: None,
            output_limit: Some(1),
        };

        assert!(run(&invocation, || false).is_err());
        Ok(())
    }

    // req: FR-ARC-013 AC 1
    #[test]
    fn stops_the_command_and_its_children_when_the_time_limit_passes() -> io::Result<()> {
        // A busy machine may not reach the marker within a short limit: then the limit grows.
        for limit in (0..10).map(|attempt| Duration::from_millis(100 << attempt)) {
            let folder = Folder::new()?;
            let closed = pipe_closed(&folder.path("pipe"));

            let outcome = folder.run(Program::Shell(HANGS), Some(limit), || false)?;

            assert_eq!(outcome.ending, Ending::TimedOut);
            assert_eq!(outcome.ending.exit_code(), Some(124));
            if folder.path("ready").exists() {
                assert!(closed.recv_timeout(GUARD).is_ok(), "a child survived");
                assert_eq!(folder.output()?, "started\n");
                return Ok(());
            }
        }
        panic!("the command never got ready");
    }

    #[test]
    fn stops_the_whole_group_when_the_caller_asks() -> io::Result<()> {
        let folder = Folder::new()?;
        let closed = pipe_closed(&folder.path("pipe"));
        let ready = folder.path("ready");

        let outcome = folder.run(Program::Shell(HANGS), Some(GUARD), || ready.exists())?;

        assert_eq!(outcome.ending, Ending::Stopped);
        assert_eq!(outcome.ending.exit_code(), None);
        assert!(closed.recv_timeout(GUARD).is_ok(), "a child survived");
        Ok(())
    }

    #[test]
    fn ends_a_group_by_force_when_it_ignores_the_first_signal() -> io::Result<()> {
        let folder = Folder::new()?;
        let closed = pipe_closed(&folder.path("pipe"));
        let ready = folder.path("ready");
        // The shell ignores the signal, and its child inherits that.
        let script = format!("trap '' TERM; {HANGS}");

        let outcome = folder.run(Program::Shell(&script), Some(GUARD), || ready.exists())?;

        assert_eq!(outcome.ending, Ending::Stopped);
        assert!(closed.recv_timeout(GUARD).is_ok(), "a child survived");
        Ok(())
    }

    // req: FR-ARC-013 AC 2
    #[test]
    fn no_other_product_code_starts_a_program() -> io::Result<()> {
        let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut folders = vec![source.join("app"), source.join("crates/argani-core/src")];
        folders.push(source.join("crates/argani-messages/src"));
        let mut found = Vec::new();
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder)? {
                let path = entry?.path();
                if path.is_dir() {
                    folders.push(path);
                    continue;
                }
                let text = fs::read_to_string(&path)?;
                let code = text.split("#[cfg(test)]").next().unwrap_or_default();
                let starts = [
                    "process::Command",
                    "Command::new",
                    "process::spawn",
                    "shell_command",
                ]
                .iter()
                .any(|name| code.contains(name));
                let name = path.file_name().unwrap_or_default();
                // A test module in a file of its own, and the runner itself.
                if starts
                    && !["runner.rs", "tests.rs", "testing.rs"]
                        .iter()
                        .any(|n| name == *n)
                {
                    found.push(path);
                }
            }
        }
        assert_eq!(found, Vec::<PathBuf>::new());
        Ok(())
    }
}
