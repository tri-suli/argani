//! What the checker needs to know of this machine while an artifact is written or accepted.

use std::path::{Component, Path, PathBuf};

use argani_core::actions::redaction;
use argani_core::checker::{Environment, program_exists};
use argani_core::home::{self, FoundTask, TaskData};

/// Runs `run` with the environment of the working directory of `task`. An action that `needs`
/// the directory does not run without it (FR-BRD-009); for any other one it stays empty.
pub fn with_environment<T>(
    task: &FoundTask,
    needs: bool,
    run: impl FnOnce(&Environment<'_>) -> T,
) -> home::Result<T> {
    let directory = match TaskData::read(&task.folder, &task.code) {
        Ok(data) => PathBuf::from(data.working_directory),
        Err(error) if needs => return Err(error),
        Err(_) => PathBuf::new(),
    };
    let variables: Vec<_> = std::env::vars_os().collect();
    Ok(run(&Environment {
        program_exists: &|program| program_exists(program, &directory),
        // shortcut: no image capture tool is detected before release phase 4, so evidence by
        // screenshot is refused; detect it with FR-ARC-026.
        screenshot_tool: false,
        recorded_criteria: &[],
        working_file: &|name| {
            let inside = !directory.as_os_str().is_empty()
                && Path::new(name)
                    .components()
                    .all(|part| matches!(part, Component::Normal(_) | Component::CurDir));
            inside
                .then(|| redaction::working_file(&directory.join(name), &variables))
                .flatten()
        },
    }))
}
