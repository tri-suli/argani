//! The subcommands whose action is not built yet. Each answers with `internal-error` and writes no
//! data. To build one, give its file in `commands` a body and remove its name here; a test holds
//! the list equal to the files that still answer so.

#[cfg(test)]
const NOT_BUILT: [&str; 31] = [
    "factory start",
    "factory step",
    "factory report-run",
    "factory split",
    "factory time-limit",
    "factory release",
    "factory record-link",
    "task wait",
    "task sync",
    "task command",
    "task approve",
    "task create-snapshot",
    "task open-round",
    "task run-acceptance",
    "task record-acceptance",
    "task add-human-evidence",
    "task run-handover-step",
    "task report-handover-step",
    "task needs-human",
    "check",
    "project propose",
    "project components",
    "project register",
    "rating classify",
    "rating propose",
    "rating decide",
    "office",
    "office stop",
    "office serve",
    "bin uninstall",
    "bin path-consent",
];

/// Whether a binary of `version` may hold these actions: only a development version may.
#[cfg(test)]
fn may_ship(version: &str, not_built: &[&str]) -> bool {
    version.ends_with("-dev") || not_built.is_empty()
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::path::Path;

    use super::*;

    /// The names of the command files below `folder` that answer with `not_built`.
    fn answering_not_built(folder: &Path, group: &str, found: &mut Vec<String>) -> io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let path = entry?.path();
            let stem = path.file_stem().unwrap_or_default().to_string_lossy();
            let word = stem.replace('_', "-");
            if path.is_dir() {
                answering_not_built(&path, &word, found)?;
            } else if fs::read_to_string(&path)?.contains(".not_built()") {
                found.push(match (group, word.as_str()) {
                    ("", _) => word,
                    // The file of `argani office` itself.
                    ("office", "launch") => group.to_owned(),
                    _ => format!("{group} {word}"),
                });
            }
        }
        Ok(())
    }

    #[test]
    fn lists_exactly_the_commands_that_are_not_built() -> io::Result<()> {
        let commands = Path::new(env!("CARGO_MANIFEST_DIR")).join("app/cli/commands");
        let mut found = Vec::new();
        answering_not_built(&commands, "", &mut found)?;
        let mut listed = NOT_BUILT.map(str::to_owned).to_vec();
        found.sort();
        listed.sort();

        assert_eq!(found, listed);
        Ok(())
    }

    #[test]
    fn allows_missing_actions_only_in_a_development_version() {
        assert!(may_ship("1.0.0-dev", &["check"]));
        assert!(may_ship("1.0.0", &[]));
        assert!(may_ship("1.0.0-rc.1", &[]));
        assert!(!may_ship("1.0.0", &["check"]));
        assert!(!may_ship("1.0.0-rc.1", &["check"]));
    }

    #[test]
    fn ships_no_missing_action_in_this_version() {
        assert!(may_ship(env!("CARGO_PKG_VERSION"), &NOT_BUILT));
    }
}
