//! The first program of a `Run:` command, found without running anything.

/// Commands of `/bin/sh` itself.
const BUILTINS: [&str; 31] = [
    ".", ":", "[", "alias", "bg", "break", "cd", "command", "continue", "echo", "eval", "exec",
    "exit", "export", "false", "fg", "getopts", "hash", "kill", "printf", "pwd", "read", "return",
    "set", "shift", "test", "trap", "true", "type", "umask", "wait",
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
    value
        .strip_prefix('`')
        .and_then(|inner| inner.strip_suffix('`'))
        .unwrap_or(value)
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
            ("(cd web && npm test)", "cd"),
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
}
