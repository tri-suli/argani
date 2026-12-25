//! External programs started by `xtask`, behind a trait so that tests can record them.

use std::path::Path;
use std::process::{Command, Stdio};

pub trait Toolbox {
    /// Returns the stdout of a command, or `None` when it cannot be started or exits with a failure.
    fn capture(&mut self, directory: &Path, command: &[&str]) -> Option<String>;
    /// Runs a command with its output shown as is, and tells whether it succeeded.
    fn run(&mut self, directory: &Path, command: &[&str]) -> bool;
}

pub struct System;

fn prepare(directory: &Path, command: &[&str]) -> Option<Command> {
    let (program, arguments) = command.split_first()?;
    let mut prepared = Command::new(program);
    prepared.args(arguments).current_dir(directory);
    Some(prepared)
}

impl Toolbox for System {
    fn capture(&mut self, directory: &Path, command: &[&str]) -> Option<String> {
        let output = prepare(directory, command)?
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).into_owned())
    }

    fn run(&mut self, directory: &Path, command: &[&str]) -> bool {
        prepare(directory, command)
            .and_then(|mut prepared| prepared.status().ok())
            .is_some_and(|status| status.success())
    }
}
