//! `before-shell` (PRD-06 section 10.4.1). The command is untrusted: every reading of it here
//! prefers a refusal or a missing `allow` over a guess about what the shell does.
//!
//! Known limits, which are not refused: a path that the shell builds or that is written relative
//! to another folder (`cd ~ && cat .argani/f`, `../.argani`, `~/./.argani`,
//! `${ARGANI_HOME:-x}`), and a segment whose first program is `argani` that redirects output into
//! the home.

use std::io;
use std::path::Path;

use argani_platform::PATHS_IGNORE_CASE;

use super::path::resolve;
use super::{Actor, Caller, Decision, Denial, Rule};
use crate::home::{ArganiHome, HomeState};

const SKILL_OPTION: &str = "--from-skill";
const SKILL_MARKER: &str = "ARGANI_TEXT";
const SKILL_HEREDOC: &str = "<<'ARGANI_TEXT'";
/// What makes the shell do more than run the launcher with its arguments.
const SHELL_CHARACTERS: [char; 11] = [';', '&', '|', '<', '>', '$', '(', ')', '\\', '#', '`'];

/// Where a path in a command ends: what separates words, commands, or a path from what is
/// told about it. Characters of a pattern or a variable stay, so that the task is still found.
const PATH_ENDS: [char; 17] = [
    ' ', '\t', '\n', '\r', '\'', '"', '`', ';', '|', '&', '<', '>', '(', ')', ':', ',', '=',
];

/// What the shell guard needs to know besides the command.
pub struct ShellEvent<'a> {
    pub command: &'a str,
    pub cwd: &'a Path,
    pub actor: Actor<'a>,
}

/// The paths of the running installation.
pub struct Installation<'a> {
    /// `None` when `$ARGANI_HOME` is not usable.
    pub home: Option<&'a ArganiHome>,
    pub user_home: Option<&'a Path>,
    /// The launcher of this package.
    pub launcher: Option<&'a Path>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SkillForm<'a> {
    /// Not a call of an Argani skill.
    Other,
    /// The standard form; the text below the first line is data of the binary.
    Standard(&'a str),
    Malformed,
    MarkerLine,
}

fn is_blank(line: &str) -> bool {
    line.chars().all(|c| matches!(c, ' ' | '\t' | '\r'))
}

fn has_skill_option(text: &str) -> bool {
    text.match_indices(SKILL_OPTION).any(|(start, word)| {
        let before = text[..start].chars().next_back();
        let after = text[start + word.len()..].chars().next();
        matches!(before, None | Some(' ' | '\t' | '\n'))
            && matches!(after, None | Some(' ' | '\t' | '\n' | '<' | '\\'))
    })
}

/// Whether a heredoc operator names the skill marker, in any spelling the shell accepts.
fn has_skill_heredoc(text: &str) -> bool {
    let bytes = text.as_bytes();
    (0..bytes.len())
        .filter(|&i| bytes[i..].starts_with(b"<<") && (i == 0 || bytes[i - 1] != b'<'))
        .any(|i| {
            let rest = &text[i + 2..];
            let word = rest
                .strip_prefix('-')
                .unwrap_or(rest)
                .trim_start_matches([' ', '\t']);
            let end = word.find([' ', '\t', '\n', ';', '&', '|', '<', '>', '(', ')']);
            let mut marker = String::new();
            let mut characters = word[..end.unwrap_or(word.len())].chars().peekable();
            while let Some(c) = characters.next() {
                let dollar_quote = c == '$' && matches!(characters.peek(), Some('\'' | '"'));
                if !dollar_quote && !matches!(c, '\'' | '"' | '\\') {
                    marker.push(c);
                }
            }
            marker == SKILL_MARKER
        })
}

fn skill_form(command: &str) -> SkillForm<'_> {
    if !has_skill_option(command) || !has_skill_heredoc(command) {
        return SkillForm::Other;
    }
    let mut lines = command.split('\n');
    let first = lines.next().unwrap_or_default();
    let opens = first
        .strip_suffix(SKILL_HEREDOC)
        .is_some_and(|before| !before.ends_with('<'));
    if !opens || !has_skill_option(first) || !lines.any(|line| line == SKILL_MARKER) {
        SkillForm::Malformed
    } else if lines.all(is_blank) {
        SkillForm::Standard(first)
    } else {
        SkillForm::MarkerLine
    }
}

/// The ways a command can write the path of the home (FR-HOK-008).
fn spellings(home: &ArganiHome, user_home: Option<&Path>, cwd: &Path) -> Vec<String> {
    let configured = home.root();
    let mut spellings = vec![
        configured.display().to_string(),
        "$ARGANI_HOME".to_owned(),
        "${ARGANI_HOME}".to_owned(),
    ];
    if let Ok(real) = resolve(cwd, configured) {
        spellings.push(real.display().to_string());
    }
    if user_home.is_some_and(|user| user.join(".argani") == configured) {
        let below_user = [
            "~/.argani",
            "$HOME/.argani",
            "${HOME}/.argani",
            "\"$HOME\"/.argani",
            "\"${HOME}\"/.argani",
        ];
        spellings.extend(below_user.map(str::to_owned));
    }
    spellings
}

/// Whether `rest`, which follows a path of the home, makes it the start of a longer file name.
fn continues_name(rest: &str) -> bool {
    let of_name = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_');
    let mut next = rest.chars();
    match next.next() {
        Some('.') => next.next().is_some_and(of_name),
        first => first.is_some_and(of_name),
    }
}

/// The first path of the home that `text` writes, up to the end of its word.
fn mention<'a>(text: &'a str, spellings: &[String], ignore_case: bool) -> Option<&'a str> {
    // ASCII folding keeps every byte where it is.
    let fold = |text: &str| {
        if ignore_case {
            text.to_ascii_lowercase()
        } else {
            text.to_owned()
        }
    };
    let folded = fold(text);
    let (start, spelled) = spellings
        .iter()
        .filter_map(|path| {
            let path = fold(path);
            folded
                .match_indices(&path)
                .map(|(start, _)| start)
                .find(|start| !continues_name(&folded[start + path.len()..]))
                .map(|start| (start, path.len()))
        })
        .min()?;
    let rest = &text[start..];
    // A spelling may itself hold quotes, so the word ends after it at the earliest.
    let end = rest[spelled..].find(PATH_ENDS);
    Some(&rest[..end.map_or(rest.len(), |end| spelled + end)])
}

/// Whether the first program of `segment` is the Argani binary.
fn runs_argani(segment: &str) -> bool {
    let mut words = segment.split([' ', '\t']).filter(|word| !word.is_empty());
    for word in &mut words {
        let assignment = word.split_once('=').is_some_and(|(name, _)| {
            let name = name.strip_suffix('+').unwrap_or(name);
            name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
                && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
        if assignment {
            // A quote left open makes the rest of the value look like a program.
            if ['"', '\'']
                .iter()
                .any(|q| word.matches(*q).count() % 2 == 1)
            {
                return false;
            }
            continue;
        }
        let program = ['"', '\'']
            .iter()
            .find_map(|q| word.strip_prefix(*q)?.strip_suffix(*q))
            .unwrap_or(word);
        return program == "argani" || program.ends_with("/argani");
    }
    false
}

/// The parts of a command that each run their own program. An `&` of a redirection (`>&`,
/// `<&`, `&>`) does not separate.
fn segments(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let mut segments = Vec::new();
    let mut start = 0;
    for (at, &byte) in bytes.iter().enumerate() {
        let before = &bytes[..at];
        let redirects = byte == b'&'
            && (bytes.get(at + 1) == Some(&b'>')
                || matches!(before, [.., b'<' | b'>']) && !matches!(before, [.., b'\\', _]));
        if matches!(byte, b';' | b'|' | b'\n' | b'&') && !redirects {
            segments.push(&text[start..at]);
            start = at + 1;
        }
    }
    segments.push(&text[start..]);
    segments
}

/// Whether a part of the command that names the home is run by something else than Argani.
fn touches_home(text: &str, spellings: &[String]) -> bool {
    segments(text).into_iter().any(|segment| {
        mention(segment, spellings, PATHS_IGNORE_CASE).is_some() && !runs_argani(segment)
    })
}

/// Whether quotes of `text` are all closed, given that it has no backslash.
fn quotes_closed(text: &str) -> bool {
    let open = text.chars().fold(None, |open, c| match open {
        None if matches!(c, '\'' | '"') => Some(c),
        Some(quote) if quote == c => None,
        other => other,
    });
    open.is_none()
}

/// The strict form of a launcher call that needs no permission question (FR-HOK-018).
fn is_launcher_call(command: &str, cwd: &Path, launcher: &Path) -> bool {
    argani_platform::panic_point("core");
    let mut lines = command.split('\n');
    let first = lines.next().unwrap_or_default();
    let Some((program, after)) = first
        .strip_prefix("sh \"")
        .and_then(|rest| rest.split_once('"'))
    else {
        return false;
    };
    let heredoc = after
        .strip_suffix('\'')
        .and_then(|rest| rest.rsplit_once("<<'"))
        .filter(|(_, marker)| {
            !marker.is_empty()
                && marker
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_')
        });
    let arguments = heredoc.map_or(after, |(before, _)| before);
    let separated = after.is_empty() || after.starts_with([' ', '\t']);
    if !separated
        || program.contains(SHELL_CHARACTERS)
        || arguments.contains(SHELL_CHARACTERS)
        || !quotes_closed(arguments)
    {
        return false;
    }
    if let Some((_, marker)) = heredoc
        && !lines.any(|line| line == marker)
    {
        return false;
    }
    let mut words = arguments.split([' ', '\t']).filter(|word| !word.is_empty());
    let lawful = words.next().is_some_and(|word| {
        word.chars().all(|c| c.is_ascii_lowercase() || c == '-')
            && (word != "bin" || words.next() == Some("path-consent"))
    });
    lawful
        && lines.all(is_blank)
        && matches!(
            (resolve(cwd, Path::new(program)), resolve(cwd, launcher)),
            (Ok(called), Ok(own)) if called == own
        )
}

/// What a failure while judging the refusals means: `guard-error` when the command names a home
/// that is there, leaving out the text of a skill call, and no opinion otherwise.
pub fn failed_shell(installation: &Installation<'_>, event: &ShellEvent<'_>) -> Option<Decision> {
    let home = installation.home.filter(|home| home.root().exists())?;
    let visible = match skill_form(event.command) {
        SkillForm::Standard(first) => first,
        _ => event.command,
    };
    let spellings = spellings(home, installation.user_home, event.cwd);
    mention(visible, &spellings, PATHS_IGNORE_CASE)
        .map(|path| Decision::deny(Rule::GuardError, path))
}

/// The home rule, rows 1 to 4. `bound` tells whether the caller works on a claimed task.
fn judge_home(
    installation: &Installation<'_>,
    event: &ShellEvent<'_>,
    visible: &str,
    bound: &dyn Fn() -> io::Result<bool>,
) -> Option<Decision> {
    let home = installation.home?;
    let spellings = spellings(home, installation.user_home, event.cwd);
    let path = mention(visible, &spellings, PATHS_IGNORE_CASE)?;
    if !touches_home(visible, &spellings) {
        return None;
    }
    let restricted = match home.check() {
        Ok(HomeState::Absent) => return None,
        Ok(HomeState::Current) => false,
        _ => true,
    };
    let own = matches!(event.actor.caller, Caller::Subagent(name) if name.starts_with("argani:"));
    let judged = own
        || !restricted
            && match bound() {
                Ok(bound) => bound,
                Err(_) => return Some(Decision::deny(Rule::GuardError, path)),
            };
    judged.then(|| {
        Decision::Deny(Denial {
            rule: Rule::ShellTouchesHome,
            path: path.to_owned(),
            logged: !restricted,
        })
    })
}

/// Rows 1 to 6: the refusals, which come before any permission.
pub fn refuse_shell(
    installation: &Installation<'_>,
    event: &ShellEvent<'_>,
    bound: &dyn Fn() -> io::Result<bool>,
) -> Option<Decision> {
    let unlogged = |rule| {
        Some(Decision::Deny(Denial {
            rule,
            path: String::new(),
            logged: false,
        }))
    };
    let visible = match skill_form(event.command) {
        SkillForm::Malformed => return unlogged(Rule::FromSkillForm),
        SkillForm::MarkerLine => return unlogged(Rule::TextMarkerLine),
        SkillForm::Standard(first) => first,
        SkillForm::Other => event.command,
    };
    judge_home(installation, event, visible, bound)
}

/// Row 7: whether the command, which nothing refuses, needs no permission question.
pub fn allows_shell(installation: &Installation<'_>, event: &ShellEvent<'_>) -> bool {
    installation
        .launcher
        .is_some_and(|launcher| is_launcher_call(event.command, event.cwd, launcher))
}

#[cfg(test)]
mod tests;
