//! One sample: one new process with its own environment, and what it answered.

use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// A process to start. Its environment holds `PATH`, `HOME`, and `ARGANI_HOME` only, so that
/// the Argani home of the person who runs the benchmark is never touched.
#[derive(Clone, Debug)]
pub struct Call {
    pub command: Vec<String>,
    pub directory: PathBuf,
    /// The file that is standard input.
    pub input: Option<PathBuf>,
    pub user_home: PathBuf,
    pub argani_home: PathBuf,
    /// Where standard output and standard error are kept until they are read.
    pub capture: PathBuf,
}

#[derive(Debug)]
pub struct Outcome {
    pub elapsed: Duration,
    pub output: String,
    pub errors: String,
}

/// Starts one new process and waits for it; `None` when it cannot be started or fails.
pub fn time_process(call: &Call) -> Option<Outcome> {
    run(call).ok().flatten()
}

fn run(call: &Call) -> io::Result<Option<Outcome>> {
    let Some((program, arguments)) = call.command.split_first() else {
        return Ok(None);
    };
    std::fs::create_dir_all(&call.capture)?;
    let (output, errors) = (call.capture.join("output"), call.capture.join("errors"));
    let mut process = Command::new(program);
    process
        .args(arguments)
        .current_dir(&call.directory)
        .env_clear()
        .envs(std::env::var_os("PATH").map(|path| ("PATH", path)))
        .env("HOME", &call.user_home)
        .env("ARGANI_HOME", &call.argani_home)
        .stdin(match &call.input {
            Some(input) => Stdio::from(File::open(input)?),
            None => Stdio::null(),
        })
        // Files, not pipes: reading a large answer must not be part of the time.
        .stdout(File::create(&output)?)
        .stderr(File::create(&errors)?);
    let started = Instant::now();
    let status = process.status()?;
    let elapsed = started.elapsed();
    if !status.success() {
        return Ok(None);
    }
    Ok(Some(Outcome {
        elapsed,
        output: std::fs::read_to_string(output)?,
        errors: std::fs::read_to_string(errors)?,
    }))
}
