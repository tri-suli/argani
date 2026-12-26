//! External programs. Only the `runner` module of the core starts them, through these functions.

use std::io;
use std::io::{PipeReader, PipeWriter};
use std::process::{Child, Command};

pub use crate::system::{
    exit_code, group_is_alive, kill_group, pending_bytes, shell_command, terminate_group,
};

/// Starts `command` as the leader of a new process group.
/// A pipe for the output of a program. Reading it never waits.
pub fn output_pipe() -> io::Result<(PipeReader, PipeWriter)> {
    let (reader, writer) = io::pipe()?;
    crate::system::set_non_blocking(&reader)?;
    Ok((reader, writer))
}

pub fn spawn(command: &mut Command) -> io::Result<Child> {
    crate::system::own_process_group(command);
    let child = command.spawn()?;
    #[cfg(debug_assertions)]
    crate::test_interface::started(command);
    Ok(child)
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use std::fs;

    use super::*;

    const INSIDE: &str = "ARGANI_PLATFORM_TEST_RECORDED_FOLDER";

    #[test]
    fn records_a_started_program_for_the_process_recorder() -> io::Result<()> {
        // The second run of this test, with the log turned on in its environment.
        if let Some(folder) = std::env::var_os(INSIDE) {
            let mut command = shell_command("exit 0");
            command.current_dir(&folder);
            return spawn(&mut command)?.wait().map(drop);
        }
        let folder = tempfile::tempdir()?;
        let log = folder.path().join("runner.jsonl");
        let run = |log: &std::path::Path| {
            let mut again = Command::new(std::env::current_exe()?);
            again
                .args([
                    "--exact",
                    "process::tests::records_a_started_program_for_the_process_recorder",
                ])
                .env(INSIDE, folder.path())
                .env("ARGANI_TEST_RUNNER_LOG", log)
                .output()
        };

        let output = run(&log)?;

        assert!(output.status.success(), "{output:?}");
        let line: serde_json::Value = serde_json::from_str(&fs::read_to_string(&log)?)?;
        assert_eq!(line["program"], "/bin/sh");
        assert_eq!(line["arguments"], serde_json::json!(["-c", "exit 0"]));
        assert_eq!(line["directory"], folder.path().to_str().unwrap());
        assert!(line["parent"].as_u64().is_some());
        // A log that cannot be written stops the process instead of losing the record.
        assert!(!run(folder.path())?.status.success());
        Ok(())
    }
}
