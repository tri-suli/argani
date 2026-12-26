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
        should_stop: &mut dyn FnMut() -> bool,
    ) -> io::Result<Outcome> {
        let stdout = self.path("output");
        let invocation = Invocation {
            program,
            directory: self.0.path(),
            limit,
            stdout: &stdout,
            stderr: None,
        };
        run(&invocation, should_stop)
    }

    fn output(&self) -> io::Result<String> {
        fs::read_to_string(self.path("output"))
    }
}

fn made_pipe(pipe: &Path) {
    assert!(
        Command::new("mkfifo")
            .arg(pipe)
            .status()
            .is_ok_and(|s| s.success())
    );
}

/// Ends when no process holds the named pipe for writing any more.
fn pipe_closed(pipe: &Path) -> mpsc::Receiver<()> {
    made_pipe(pipe);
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
        &mut || false,
    )?;

    assert_eq!(outcome.ending, Ending::Exited(3));
    assert_eq!(outcome.ending.exit_code(), Some(3));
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
    };

    run(&invocation, &mut || false)?;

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
        &mut || false,
    )?;

    assert_eq!(outcome.ending, Ending::Exited(0));
    assert_eq!(folder.output()?, "$HOME; x\n");
    Ok(())
}

#[test]
fn records_the_exit_code_of_the_shell_as_it_is() -> io::Result<()> {
    let folder = Folder::new()?;

    let missing = folder.run(Program::Shell("argani-no-such-program"), None, &mut || {
        false
    })?;
    let killed = folder.run(Program::Shell("kill -KILL $$"), None, &mut || false)?;

    assert_eq!(missing.ending.exit_code(), Some(127));
    assert_eq!(killed.ending.exit_code(), Some(137));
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
    };
    assert!(run(&invocation, &mut || false).is_err());

    invocation.stderr = Some(&taken);
    assert!(run(&invocation, &mut || false).is_err());
    invocation.stdout = &taken;
    assert!(run(&invocation, &mut || false).is_err());
    Ok(())
}

// req: FR-ARC-013 AC 1
#[test]
fn stops_the_command_and_its_children_when_the_time_limit_passes() -> io::Result<()> {
    // A busy machine may not reach the marker within a short limit: then the limit grows.
    for limit in (0..10).map(|attempt| Duration::from_millis(100 << attempt)) {
        let folder = Folder::new()?;
        let closed = pipe_closed(&folder.path("pipe"));

        let outcome = folder.run(Program::Shell(HANGS), Some(limit), &mut || false)?;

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

    let outcome = folder.run(Program::Shell(HANGS), Some(GUARD), &mut || ready.exists())?;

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

    let outcome = folder.run(Program::Shell(&script), Some(GUARD), &mut || ready.exists())?;

    assert_eq!(outcome.ending, Ending::Stopped);
    assert!(closed.recv_timeout(GUARD).is_ok(), "a child survived");
    Ok(())
}

#[test]
fn keeps_every_line_when_the_command_opens_its_own_streams_again() -> io::Result<()> {
    let folder = Folder::new()?;

    folder.run(
        Program::Shell(
            "echo one; echo two >&2; echo again >/dev/stderr; echo more >/dev/stdout; echo three",
        ),
        None,
        &mut || false,
    )?;

    assert_eq!(folder.output()?, "one\ntwo\nagain\nmore\nthree\n");
    Ok(())
}

#[test]
fn ends_a_command_whose_output_has_no_end_and_says_so() -> io::Result<()> {
    let folder = Folder::new()?;
    let stdout = folder.path("output");
    let invocation = Invocation {
        program: Program::Shell("exec yes"),
        directory: folder.0.path(),
        limit: Some(GUARD),
        stdout: &stdout,
        stderr: None,
    };

    let outcome = run_within(&invocation, &mut || false, 100_000)?;

    assert_eq!(outcome.ending, Ending::TooMuchOutput);
    assert_eq!(outcome.ending.exit_code(), None);
    assert!(outcome.stdout.read()?.len() <= 100_000);
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn reports_output_that_cannot_be_written_and_ends_the_command() -> io::Result<()> {
    let folder = Folder::new()?;
    let invocation = Invocation {
        program: Program::Shell("exec yes"),
        directory: folder.0.path(),
        limit: Some(GUARD),
        stdout: Path::new("/dev/full"),
        stderr: None,
    };

    let error = run(&invocation, &mut || false).map(|outcome| outcome.ending);

    assert_eq!(error.map_err(|e| e.kind()), Err(io::ErrorKind::StorageFull));
    Ok(())
}

#[test]
fn does_not_wait_for_a_process_that_the_program_leaves_behind() -> io::Result<()> {
    let folder = Folder::new()?;
    let gate = folder.path("gate");
    made_pipe(&gate);

    // Holds the output open until the gate is written, long after the command ended.
    let outcome = folder.run(
        Program::Shell("(read line <gate) & echo done"),
        Some(GUARD),
        &mut || false,
    )?;

    assert_eq!(outcome.ending, Ending::Exited(0));
    assert_eq!(folder.output()?, "done\n");
    fs::write(gate, "\n")
}

#[test]
fn gives_the_whole_group_time_to_end_after_the_first_signal() -> io::Result<()> {
    let folder = Folder::new()?;
    let program = "trap ': >leader-handled; echo bye; exit 0' TERM; \
        (trap ': >child-handled; exit 0' TERM; sleep 600 & : >ready; wait) & wait";

    let outcome = folder.run(Program::Shell(program), Some(GUARD), &mut || {
        folder.path("ready").exists()
    })?;

    assert_eq!(outcome.ending, Ending::Stopped);
    assert!(folder.path("leader-handled").exists());
    assert!(folder.path("child-handled").exists());
    assert_eq!(folder.output()?, "bye\n");
    Ok(())
}

/// Product sources that may name the process type of the standard library: the runner and the
/// functions of the platform that it starts programs with.
const MAY_START_PROGRAMS: [&str; 5] = [
    "argani-core/src/runner.rs",
    "argani-platform/src/process.rs",
    "argani-platform/src/system/unix.rs",
    "argani-platform/src/system/windows.rs",
    "argani-platform/src/test_interface.rs",
];

/// The source without its test modules.
fn product_part(source: &str) -> String {
    let mut lines = source.lines();
    let mut kept = String::new();
    while let Some(line) = lines.next() {
        if line.trim() != "#[cfg(test)]" {
            kept.push_str(line);
            kept.push('\n');
            continue;
        }
        let Some(next) = lines.next() else { break };
        let declares = next.trim_start().trim_start_matches("pub ");
        if !declares.starts_with("mod ") && !declares.starts_with("pub(crate) mod ") {
            kept.push_str(next);
            kept.push('\n');
        } else if next.ends_with('{') {
            let close = format!("{}}}", &next[..next.len() - next.trim_start().len()]);
            lines.by_ref().find(|line| *line == close);
        }
    }
    kept
}

/// Whether the code names `Command`, other than the acceptance method of that name.
fn names_the_process_type(source: &str) -> bool {
    product_part(source)
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("//") && *line != "Command,")
        .any(|line| {
            line.replace("Method::Command", "")
                .replace("Self::Command", "")
                .split(|c: char| !c.is_alphanumeric() && c != '_')
                .any(|word| word == "Command" || word == "shell_command")
        })
}

// req: FR-ARC-013 AC 2, FR-TEC-006 AC 2
#[test]
fn no_other_product_code_starts_a_program() -> io::Result<()> {
    assert!(names_the_process_type(
        "use std::process::Command as Shell;"
    ));
    assert!(names_the_process_type(
        "fn f() { process::shell_command(\"git status\").status(); }"
    ));
    assert!(names_the_process_type(
        "#[cfg(test)]\nmod a {\n    use x;\n}\nfn f() { process::Command::new(a); }"
    ));
    assert!(!names_the_process_type(
        "#[cfg(test)]\nmod a {\n    Command::new(x);\n}\n#[cfg(test)]\nmod tests;"
    ));
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut folders = vec![workspace.join("app"), workspace.join("crates")];
    let mut offenders = Vec::new();
    let mut scanned = 0;
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let name = path.to_string_lossy().replace('\\', "/");
            if path.is_dir() {
                folders.push(path);
            } else if name.ends_with(".rs")
                && !name.ends_with("/tests.rs")
                // The helpers of the tests, compiled only with them.
                && !name.ends_with("/home/testing.rs")
                && !name.contains("/tests/")
            {
                scanned += 1;
                if !MAY_START_PROGRAMS
                    .iter()
                    .any(|allowed| name.ends_with(allowed))
                    && names_the_process_type(&fs::read_to_string(&path)?)
                {
                    offenders.push(name);
                }
            }
        }
    }
    assert!(scanned > 20, "{scanned}");
    assert_eq!(offenders, Vec::<String>::new());
    Ok(())
}

#[test]
fn ends_by_force_a_child_that_outlives_the_leader_of_its_group() -> io::Result<()> {
    let folder = Folder::new()?;
    let closed = pipe_closed(&folder.path("pipe"));
    let ready = folder.path("ready");
    // Only the child ignores the signal, so the shell that leads the group ends at once.
    let script = "(trap '' TERM; exec 3>pipe; : >ready; exec sleep 30) & wait";

    let outcome = folder.run(Program::Shell(script), Some(GUARD), &mut || ready.exists())?;

    assert_eq!(outcome.ending, Ending::Stopped);
    // Shorter than the child lives by itself.
    assert!(
        closed.recv_timeout(Duration::from_secs(10)).is_ok(),
        "a child survived"
    );
    Ok(())
}

/// Writes more than the safety limit of the test, but only once it is asked to end.
const FLOODS_WHEN_STOPPED: &str =
    "trap 'head -c 200000 /dev/zero; exit 0' TERM; : >ready; sleep 30 & wait";

impl Folder {
    fn run_with_little_room(
        &self,
        program: &str,
        limit: Duration,
        should_stop: &mut dyn FnMut() -> bool,
    ) -> io::Result<Ending> {
        let stdout = self.path("output");
        let invocation = Invocation {
            program: Program::Shell(program),
            directory: self.0.path(),
            limit: Some(limit),
            stdout: &stdout,
            stderr: None,
        };
        run_within(&invocation, should_stop, 100_000).map(|outcome| outcome.ending)
    }
}

#[test]
fn output_written_while_a_command_is_stopped_does_not_change_why_it_was_stopped() -> io::Result<()>
{
    let folder = Folder::new()?;
    let ready = folder.path("ready");
    let ending = folder.run_with_little_room(FLOODS_WHEN_STOPPED, GUARD, &mut || ready.exists())?;
    assert_eq!(ending, Ending::Stopped);

    for attempt in 0..8 {
        let folder = Folder::new()?;
        let limit = Duration::from_millis(200 << attempt);
        let ending = folder.run_with_little_room(FLOODS_WHEN_STOPPED, limit, &mut || false)?;
        assert_eq!(ending, Ending::TimedOut);
        if folder.path("ready").exists() {
            return Ok(());
        }
    }
    panic!("the shell never got ready");
}

#[test]
fn a_command_that_ends_by_itself_with_too_much_output_says_so() -> io::Result<()> {
    let folder = Folder::new()?;

    let ending = folder.run_with_little_room("head -c 200000 /dev/zero", GUARD, &mut || false)?;

    assert_eq!(ending, Ending::TooMuchOutput);
    Ok(())
}
