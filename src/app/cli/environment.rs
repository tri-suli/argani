//! What the checker needs to know of this machine while an artifact is written or accepted.

use std::path::{Component, Path, PathBuf};

use argani_core::actions::redaction;
use argani_core::checker::{Environment, program_exists};
use argani_core::home::{FoundTask, TaskData};

/// Runs `run` with the environment of the working directory of `task`.
pub fn with_environment<T>(task: &FoundTask, run: impl FnOnce(&Environment<'_>) -> T) -> T {
    // Without task data nothing of the working directory is found.
    let directory = TaskData::read(&task.folder, &task.code)
        .map(|data| PathBuf::from(data.working_directory))
        .unwrap_or_default();
    let variables: Vec<_> = std::env::vars_os().collect();
    run(&Environment {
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
    })
}
