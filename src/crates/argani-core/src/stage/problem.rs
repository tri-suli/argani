//! Why a task cannot be read, and the `task-unreadable` message for it.

use std::path::Path;

use argani_messages::{Body, Key, Language, entry, fill, key};

/// A cause of stage `error`. File names are relative to the task folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TaskProblem {
    /// The project configuration cannot be read.
    ConfigUnreadable,
    /// A file of the task cannot be read; `None` is the task folder itself.
    Unreadable(Option<String>),
    RequestMissing,
    /// `revisions/<number>/` has files but no `revise-note.md`.
    RevisionStopped {
        number: u32,
    },
    /// A round folder that the flow cannot have made.
    InvalidRound {
        folder: String,
    },
    /// A folder of `tasks/` whose name is not `<nn>-<slug>`. The board finds these; no file of
    /// such a folder is derived.
    InvalidFolderName,
    /// The files match no rule.
    UnknownLayout,
}

impl TaskProblem {
    /// The cause and the action of `task-unreadable`, for the task `task` in `folder` of the
    /// project configured by `project_file`.
    pub fn message(
        &self,
        language: Language,
        task: &str,
        folder: &Path,
        project_file: &Path,
    ) -> (String, String) {
        let inside = |name: &str| folder.join(name).display().to_string();
        let (problem, fix, file) = match self {
            Self::ConfigUnreadable => (
                key::TASK_UNREADABLE_PROBLEM_UNREADABLE,
                key::TASK_UNREADABLE_FIX_UNREADABLE,
                project_file.display().to_string(),
            ),
            Self::Unreadable(name) => (
                key::TASK_UNREADABLE_PROBLEM_UNREADABLE,
                key::TASK_UNREADABLE_FIX_UNREADABLE,
                name.as_deref()
                    .map_or_else(|| folder.display().to_string(), inside),
            ),
            Self::RequestMissing => (
                key::TASK_UNREADABLE_PROBLEM_MISSING,
                key::TASK_UNREADABLE_FIX_REPAIR_OR_CANCEL,
                inside("request.md"),
            ),
            Self::RevisionStopped { .. } => (
                key::TASK_UNREADABLE_PROBLEM_REVISION_STOPPED,
                key::TASK_UNREADABLE_FIX_REVISION_STOPPED,
                String::new(),
            ),
            Self::InvalidRound { folder } => (
                key::TASK_UNREADABLE_PROBLEM_INVALID_ROUND,
                key::TASK_UNREADABLE_FIX_REPAIR_OR_CANCEL,
                inside(folder),
            ),
            Self::InvalidFolderName => (
                key::TASK_UNREADABLE_PROBLEM_INVALID_FOLDER_NAME,
                key::TASK_UNREADABLE_FIX_INVALID_FOLDER_NAME,
                folder.display().to_string(),
            ),
            Self::UnknownLayout => (
                key::TASK_UNREADABLE_PROBLEM_UNKNOWN_LAYOUT,
                key::TASK_UNREADABLE_FIX_REPAIR_OR_CANCEL,
                folder.display().to_string(),
            ),
        };
        let number = match self {
            Self::RevisionStopped { number } => number.to_string(),
            _ => String::new(),
        };
        let values = [("file", &*file), ("number", &*number), ("task", task)];
        let problem = label(language, problem, &values);
        let fix = label(language, fix, &values);
        cause_action(
            language,
            key::TASK_UNREADABLE,
            &[("task", task), ("problem", &problem), ("fix", &fix)],
        )
    }
}

/// The filled text of a label; empty for a key of another kind.
pub(crate) fn label(language: Language, label: Key, values: &[(&str, &str)]) -> String {
    match entry(language, label).map(|entry| &entry.body) {
        Some(Body::Text { text }) => fill(text, values).unwrap_or_default(),
        _ => String::new(),
    }
}

/// The filled cause and action of an entry; empty for a key of another kind.
pub(crate) fn cause_action(
    language: Language,
    message: Key,
    values: &[(&str, &str)],
) -> (String, String) {
    let filled = |text| fill(text, values).unwrap_or_default();
    match entry(language, message).map(|entry| &entry.body) {
        Some(Body::CauseAction { cause, action }) => (filled(cause), filled(action)),
        _ => (String::new(), String::new()),
    }
}

#[cfg(test)]
mod tests {
    use argani_messages::{Language, key};

    use super::{cause_action, label};

    #[test]
    fn gives_no_text_for_a_key_of_another_kind() {
        assert_eq!(label(Language::En, key::TASK_UNREADABLE, &[]), "");
        let found = cause_action(Language::En, key::TASK_UNREADABLE_TITLE, &[]);
        assert_eq!(found, (String::new(), String::new()));
    }
}
