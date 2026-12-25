//! External programs started by `xtask`, behind a trait so that tests can record them.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Stdio};

/// What a command that could be started has left behind.
pub struct Captured {
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

pub trait Toolbox {
    /// Returns the exit code and output of a command, or `None` when it cannot be started.
    fn output(&mut self, directory: &Path, command: &[&str]) -> Option<Captured>;
    /// Runs a command with its output shown as is and with extra environment variables, and tells
    /// whether it succeeded.
    fn run_with(
        &mut self,
        directory: &Path,
        command: &[&str],
        variables: &[(&str, &OsStr)],
    ) -> bool;

    /// Returns the stdout of a command, or `None` when it cannot be started or exits with a failure.
    fn capture(&mut self, directory: &Path, command: &[&str]) -> Option<String> {
        self.output(directory, command)
            .filter(|captured| captured.code == Some(0))
            .map(|captured| captured.stdout)
    }

    fn run(&mut self, directory: &Path, command: &[&str]) -> bool {
        self.run_with(directory, command, &[])
    }
}

pub struct System;

fn prepare(directory: &Path, command: &[&str]) -> Option<Command> {
    let (program, arguments) = command.split_first()?;
    let mut prepared = Command::new(program);
    prepared.args(arguments).current_dir(directory);
    Some(prepared)
}

impl Toolbox for System {
    fn output(&mut self, directory: &Path, command: &[&str]) -> Option<Captured> {
        let output = prepare(directory, command)?
            .stdin(Stdio::null())
            .output()
            .ok()?;
        Some(Captured {
            code: output.status.code(),
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        })
    }

    fn run_with(
        &mut self,
        directory: &Path,
        command: &[&str],
        variables: &[(&str, &OsStr)],
    ) -> bool {
        prepare(directory, command)
            .and_then(|mut prepared| prepared.envs(variables.iter().copied()).status().ok())
            .is_some_and(|status| status.success())
    }
}
