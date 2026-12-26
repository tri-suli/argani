//! The first program of a `Run:` command, found without running anything.

/// Commands and reserved words of the POSIX shell itself.
const BUILTINS: [&str; 45] = [
    ".", ":", "[", "alias", "bg", "break", "cd", "command", "continue", "echo", "eval", "exec",
    "exit", "export", "false", "fg", "getopts", "hash", "kill", "printf", "pwd", "read", "return",
    "set", "shift", "test", "trap", "true", "type", "umask", "wait", "unset", "readonly", "times",
    "ulimit", "unalias", "local", "!", "{", "(", "if", "for", "while", "until", "case",
];

/// Splits a command with the quoting rules of the shell; `None` when a quote is not closed.
fn words(command: &str) -> Option<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut characters = command.chars();
    while let Some(character) = characters.next() {
        match character {
            '\'' | '"' => {
                let word = word.get_or_insert_default();
                loop {
                    match characters.next()? {
                        end if end == character => break,
                        '\\' if character == '"' => word.push(characters.next()?),
                        inside => word.push(inside),
                    }
                }
            }
            '\\' => word.get_or_insert_default().push(characters.next()?),
            '#' if word.is_none() => break,
            // A `(` that opens a subshell is a word; one inside `$(` only ends the word before it.
            '(' if word.is_none() => words.push("(".to_owned()),
            ' ' | '\t' | ';' | '&' | '|' | '(' | ')' | '<' | '>' => words.extend(word.take()),
            other => word.get_or_insert_default().push(other),
        }
    }
    words.extend(word);
    Some(words)
}

fn is_assignment(word: &str) -> bool {
    word.split_once('=').is_some_and(|(name, _)| {
        name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    })
}

/// The command without the code span that wraps all of it.
pub(super) fn unwrapped(value: &str) -> &str {
    let ticks = value.len() - value.trim_start_matches('`').len();
    let fence = &value[..ticks];
    value[ticks..]
        .strip_suffix(fence)
        // As CommonMark reads a span: it ends at the first run of the same length.
        .filter(|inner| ticks > 0 && inner.split(|c| c != '`').all(|run| run.len() != ticks))
        .map_or(value, str::trim)
}

/// The first word after the variable assignments; `None` when the command cannot be split.
pub(super) fn program(command: &str) -> Option<String> {
    let words = words(command)?;
    let program = words.into_iter().find(|word| !is_assignment(word));
    Some(program.unwrap_or_default())
}

pub(super) fn is_builtin(program: &str) -> bool {
    BUILTINS.contains(&program)
}

#[cfg(test)]
mod tests {
    use super::{is_builtin, program, unwrapped};

    // req: FR-ART-008
    #[test]
    fn takes_the_first_word_after_the_assignments() {
        for (command, expected) in [
            ("npm test -- totals", "npm"),
            ("CI=1 _X2='a b' npm test", "npm"),
            ("\"my tool\" --x", "my tool"),
            ("my\\ tool", "my tool"),
            ("\"a\\\"b\"", "a\"b"),
            ("(cd web && npm test)", "("),
            ("true&&false", "true"),
            ("1=2 x", "1=2"),
            ("a-b=2", "a-b=2"),
            ("npm test # it's fine", "npm"),
            ("a#b", "a#b"),
            ("X=1", ""),
        ] {
            assert_eq!(program(command).as_deref(), Some(expected), "{command}");
        }
    }

    // req: FR-ART-008
    #[test]
    fn cannot_split_an_open_quote() {
        for command in ["npm \"test", "npm 'test", "npm \\", "npm \"a\\"] {
            assert_eq!(program(command), None, "{command}");
        }
    }

    #[test]
    fn unwraps_one_code_span_and_knows_builtins() {
        assert_eq!(unwrapped("`pytest x`"), "pytest x");
        assert_eq!(unwrapped("`open"), "`open");
        assert!(is_builtin("test") && !is_builtin("npm"));
    }

    #[test]
    fn knows_the_commands_and_keywords_of_the_shell() {
        for command in [
            "! grep -r TODO src",
            "unset CI; npm test",
            "readonly A=1; npm test",
            "times",
            "ulimit -n 10; npm test",
            "unalias ll",
            "local x",
            "{ npm test; }",
            "(cd web && npm test)",
            "((1))",
            "if grep x y; then exit 1; fi",
            "for f in a b; do test -f $f; done",
            "while false; do :; done",
            "until true; do :; done",
            "case a in a) true;; esac",
        ] {
            assert!(
                program(command).is_some_and(|program| is_builtin(&program)),
                "{command}"
            );
        }
        for command in ["source env.sh", "[[ -f x ]]"] {
            assert!(
                program(command).is_some_and(|program| !is_builtin(&program)),
                "{command}"
            );
        }
    }

    #[test]
    fn unwraps_a_code_span_of_any_length() {
        assert_eq!(unwrapped("`` npm test ``"), "npm test");
        assert_eq!(unwrapped("```a ` b```"), "a ` b");
        assert_eq!(unwrapped("`a` && `b`"), "`a` && `b`");
        assert_eq!(unwrapped("``open`"), "``open`");
    }
}
