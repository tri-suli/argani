//! The form of every subcommand, for the `usage` message and for the names in messages and events.
//! `clap` errors carry no context here, so argv is matched against this table (FR-TEC-007).

use std::path::{Path, PathBuf};

/// A form that a person types as a slash command (PRD-02 section 10.1).
struct Skill {
    command: &'static str,
    forms: &'static [&'static str],
}

struct Subcommand {
    group: &'static str,
    action: Option<&'static str>,
    /// The row of PRD-09 section 10.2 without internal options; none for an internal action.
    terminal: Option<&'static str>,
    skill: Option<Skill>,
}

const fn terminal(group: &'static str, action: &'static str, form: &'static str) -> Subcommand {
    Subcommand {
        group,
        action: Some(action),
        terminal: Some(form),
        skill: None,
    }
}

const SUBCOMMANDS: &[Subcommand] = &[
    Subcommand {
        group: "factory",
        action: Some("start"),
        terminal: Some("argani factory start [--project-dir <path>]"),
        skill: Some(Skill {
            command: "/argani:factory",
            forms: &[
                "/argani:factory [in <dir>] <deskripsi>",
                "/argani:factory [in <dir>] \"<deskripsi>\" --fixes <task-asal>",
                "/argani:factory [in <dir>] <task> [--takeover]",
            ],
        }),
    },
    terminal(
        "factory",
        "step",
        "argani factory step <task> --session <id>",
    ),
    terminal(
        "factory",
        "report-run",
        "argani factory report-run <task> --session <id>",
    ),
    terminal(
        "factory",
        "split",
        "argani factory split <task> --session <id>",
    ),
    terminal(
        "factory",
        "time-limit",
        "argani factory time-limit <task> --session <id>",
    ),
    terminal(
        "factory",
        "release",
        "argani factory release <task> --session <id>",
    ),
    terminal(
        "factory",
        "record-link",
        "argani factory record-link <task> --session <id>",
    ),
    terminal("task", "wait", "argani task wait <task> --session <id>"),
    terminal("task", "sync", "argani task sync <task> [--session <id>]"),
    Subcommand {
        group: "task",
        action: Some("command"),
        terminal: Some("argani task command [--revise-target intent|spec]"),
        skill: Some(Skill {
            command: "/argani:task",
            forms: &[
                "/argani:task answer <task> [in <dir>] <jawaban>",
                "/argani:task cancel <task> [in <dir>] [<alasan>]",
                "/argani:task revise <task> [in <dir>] <catatan>",
                "/argani:task rework <task> [in <dir>] <catatan>",
                "/argani:task rate <task> [in <dir>] [<alasan 1>; <alasan 2> ...]",
                "/argani:task rate <task> [in <dir>] --withdraw",
                "/argani:task link <task> [in <dir>] --to <task-asal> --type fix|follow-up",
                "/argani:task link <task> [in <dir>] --type fix|follow-up",
                "/argani:task link <task> [in <dir>] --remove <task-asal>",
            ],
        }),
    },
    terminal(
        "task",
        "approve",
        "argani task approve <task> intent|spec [--session <id>]",
    ),
    terminal(
        "task",
        "create-snapshot",
        "argani task create-snapshot <task> --session <id>",
    ),
    terminal(
        "task",
        "open-round",
        "argani task open-round <task> --session <id>",
    ),
    terminal(
        "task",
        "run-acceptance",
        "argani task run-acceptance <task> --session <id>",
    ),
    terminal(
        "task",
        "record-acceptance",
        "argani task record-acceptance <task>",
    ),
    terminal(
        "task",
        "add-human-evidence",
        "argani task add-human-evidence <task> --session <id>",
    ),
    terminal(
        "task",
        "run-handover-step",
        "argani task run-handover-step <task> --session <id>",
    ),
    terminal(
        "task",
        "report-handover-step",
        "argani task report-handover-step <task> --session <id>",
    ),
    terminal(
        "task",
        "needs-human",
        "argani task needs-human <task> <alasan> --session <id>",
    ),
    Subcommand {
        group: "check",
        action: None,
        terminal: Some("argani check <task> <nama berkas> [--dir <path>]"),
        skill: None,
    },
    Subcommand {
        group: "project",
        action: Some("propose"),
        terminal: Some("argani project propose [--dir <path>] [--project-dir <path>]"),
        skill: Some(Skill {
            command: "/argani:init",
            forms: &["/argani:init"],
        }),
    },
    terminal(
        "project",
        "components",
        "argani project components [--project-dir <path>]",
    ),
    terminal(
        "project",
        "register",
        "argani project register [--dir <path>]",
    ),
    Subcommand {
        group: "board",
        action: None,
        terminal: Some("argani board [--all] [--dir <path>] [--write]"),
        skill: Some(Skill {
            command: "/argani:board",
            forms: &["/argani:board [--all]"],
        }),
    },
    terminal("rating", "classify", "argani rating classify <task>"),
    terminal("rating", "propose", "argani rating propose <task>"),
    terminal("rating", "decide", "argani rating decide <IMP#n>"),
    Subcommand {
        group: "office",
        action: None,
        terminal: Some("argani office [--port <n>]"),
        skill: Some(Skill {
            command: "/argani:office",
            forms: &["/argani:office [--port <port>]", "/argani:office stop"],
        }),
    },
    terminal("office", "stop", "argani office stop"),
    Subcommand {
        group: "office",
        action: Some("serve"),
        terminal: None,
        skill: None,
    },
    terminal("bin", "uninstall", "argani bin uninstall"),
    terminal("bin", "path-consent", "argani bin path-consent <yes|no>"),
];

/// What argv asks for, as far as the table knows it.
pub struct Matched {
    group: Option<&'static str>,
    action: Option<&'static str>,
    from_skill: bool,
    directory: Option<PathBuf>,
}

/// The longest group and action that the first two words of `arguments` name. `arguments`
/// starts with the program.
pub fn matched(arguments: &[String]) -> Matched {
    let mut words = arguments
        .iter()
        .skip(1)
        .filter(|word| !word.starts_with('-'));
    let group = words.next().and_then(|word| {
        SUBCOMMANDS
            .iter()
            .find(|row| row.group == word)
            .map(|row| row.group)
    });
    let action = words.next().and_then(|word| {
        SUBCOMMANDS
            .iter()
            .filter(|row| Some(row.group) == group)
            .filter_map(|row| row.action)
            .find(|action| action == word)
    });
    let after_option = arguments.iter().skip_while(|word| *word != "--dir").nth(1);
    let directory = arguments
        .iter()
        .find_map(|word| word.strip_prefix("--dir="))
        .or(after_option.map(String::as_str))
        .map(PathBuf::from);
    Matched {
        directory,
        group,
        action,
        from_skill: arguments.iter().any(|word| word == "--from-skill"),
    }
}

impl Matched {
    /// The value of `--dir`, which also decides the language of the messages. Taken from argv,
    /// so that it is known when the arguments are wrong.
    pub fn directory(&self) -> Option<&Path> {
        self.directory.as_deref()
    }

    /// The name in messages and events, such as `task sync`; never taken from the input.
    pub fn name(&self) -> String {
        match (self.group, self.action) {
            (Some(group), Some(action)) => format!("{group} {action}"),
            (Some(group), None) => group.to_owned(),
            _ => "argani".to_owned(),
        }
    }

    /// Whether what goes wrong is shown to a person instead of written as JSON (FR-ARC-010).
    pub fn is_shown(&self) -> bool {
        !self.from_skill
            && matches!(
                (self.group, self.action),
                (Some("office"), None | Some("stop")) | (Some("bin"), Some("uninstall"))
            )
    }

    /// `{command}` and `{forms}` of the `usage` message.
    pub fn usage(&self) -> (String, String) {
        let rows = || {
            SUBCOMMANDS.iter().filter(|row| {
                Some(row.group) == self.group
                    && self.action.is_none_or(|action| row.action == Some(action))
            })
        };
        // The text of these two is always empty from a terminal, so only the slash command works.
        let text_only = matches!(self.name().as_str(), "factory start" | "task command");
        if (self.from_skill || text_only)
            && let Some(skill) = rows().find_map(|row| row.skill.as_ref())
        {
            return (skill.command.to_owned(), skill.forms.join(", "));
        }
        let forms: Vec<&str> = rows().filter_map(|row| row.terminal).collect();
        if forms.is_empty() {
            let forms = "argani <kelompok> <aksi> [argumen], argani help";
            return ("argani".to_owned(), forms.to_owned());
        }
        (format!("argani {}", self.name()), forms.join(", "))
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;
    use crate::cli::arguments::Arguments;

    #[derive(Clone, Copy)]
    enum Target {
        Subcommand(&'static str),
        /// A function of the core; `core_functions` names each, so that it cannot go away.
        Core,
        NotBuilt,
    }
    use Target::{Core, NotBuilt, Subcommand as Cli};

    /// The logical actions of PRD-04 section 10.4.
    const LOGICAL_ACTIONS: [(&str, Target); 24] = [
        ("start the factory", Cli("factory start")),
        ("factory step", Cli("factory step")),
        ("report the end of an agent run", Cli("factory report-run")),
        ("approve intent or spec", Cli("task approve")),
        ("create the snapshot", Cli("task create-snapshot")),
        ("open a round or a drift round", Cli("task open-round")),
        ("run the command criteria", Cli("task run-acceptance")),
        ("record criterion results", Cli("task record-acceptance")),
        ("add human evidence", Cli("task add-human-evidence")),
        ("check drift", NotBuilt),
        ("run a handover step", Cli("task run-handover-step")),
        ("report a handover step", Cli("task report-handover-step")),
        ("record needs human", Cli("task needs-human")),
        ("change the time limit", Cli("factory time-limit")),
        ("split a task", Cli("factory split")),
        ("record a follow-up link", Cli("factory record-link")),
        ("change a follow-up link", Cli("task command")),
        ("answer", Cli("task command")),
        ("wait for the answer", Cli("task wait")),
        ("scope status", Core),
        ("release the claim", Cli("factory release")),
        ("synchronise", Cli("task sync")),
        ("register a project", Cli("project register")),
        ("compute the board", Cli("board")),
    ];

    /// Scope status is part of the board (PRD-05 FR-BRD-026).
    fn core_functions() {
        let _scope_status = argani_core::board::compute;
    }

    fn words(text: &str) -> Vec<String> {
        text.split(' ').map(str::to_owned).collect()
    }

    fn name(row: &Subcommand) -> String {
        row.action.map_or_else(
            || row.group.to_owned(),
            |action| format!("{} {action}", row.group),
        )
    }

    /// Every subcommand that clap declares, without `hook` and `help`.
    fn declared() -> Vec<String> {
        let mut found = Vec::new();
        for group in Arguments::command().get_subcommands() {
            if group.get_name() == "hook" {
                continue;
            }
            if !group.has_subcommands() || group.get_name() == "office" {
                found.push(group.get_name().to_owned());
            }
            for action in group.get_subcommands() {
                found.push(format!("{} {}", group.get_name(), action.get_name()));
            }
        }
        found.sort();
        found
    }

    #[test]
    fn has_a_row_for_every_declared_subcommand() {
        let mut rows: Vec<String> = SUBCOMMANDS.iter().map(name).collect();
        rows.sort();

        assert_eq!(rows, declared());
    }

    /// Not yet all of FR-ARC-008 AC 3: checking drift has no function.
    #[test]
    fn maps_every_logical_action_to_one_subcommand_or_core_function() {
        core_functions();
        let mut without = Vec::new();
        for (action, target) in LOGICAL_ACTIONS {
            match target {
                Cli(subcommand) => {
                    let found = declared().iter().filter(|name| *name == subcommand).count();
                    assert_eq!(found, 1, "{action}");
                }
                Core => {}
                NotBuilt => without.push(action),
            }
        }
        assert_eq!(without, ["check drift"]);
    }

    #[test]
    fn matches_the_longest_group_and_action() {
        let found = |text| matched(&words(text)).name();

        assert_eq!(found("argani factory step WEB-12"), "factory step");
        assert_eq!(found("argani factory stop"), "factory");
        assert_eq!(found("argani board --all"), "board");
        assert_eq!(found("argani step"), "argani");
    }
}
