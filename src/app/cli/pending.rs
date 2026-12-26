//! The subcommands whose action is not built yet. Each answers with `internal-error` and writes no
//! data. To build one, give its file in `commands` a body and remove its name here; a test holds
//! the list equal to the subcommands that answer so.

#[cfg(test)]
pub const NOT_BUILT: [&str; 30] = [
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
    use super::*;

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
