//! Requirement and defect markers, and the tests that carry them.

use std::collections::BTreeSet;
use std::fmt;

use serde::Deserialize;

use crate::structure::tokens::{Kind, Language, Token, closing, lex};

#[derive(Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Suite {
    #[serde(rename = "pr")]
    Pr,
    #[serde(rename = "weekly")]
    Weekly,
    #[serde(rename = "nightly")]
    Nightly,
    #[serde(rename = "release")]
    Release,
    #[serde(rename = "before-1.0")]
    BeforeFirstRelease,
}

impl fmt::Display for Suite {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Pr => "pr",
            Self::Weekly => "weekly",
            Self::Nightly => "nightly",
            Self::Release => "release",
            Self::BeforeFirstRelease => "before-1.0",
        })
    }
}

#[derive(PartialEq, Debug)]
pub enum Marker {
    /// Identifiers with their optional acceptance criterion.
    Requirements(Vec<(String, Option<u32>)>),
    /// Issue number of a defect.
    Bug(u32),
}

/// `FR-<CODE>-<NNN>`, `NFR-<CODE>-<NNN>`, or `M-<CODE>-<NN>`.
pub fn is_identifier(text: &str) -> bool {
    let mut parts = text.split('-');
    let (Some(kind), Some(code), Some(number), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return false;
    };
    let digits = match kind {
        "FR" | "NFR" => 3,
        "M" => 2,
        _ => return false,
    };
    !code.is_empty()
        && code.bytes().all(|b| b.is_ascii_uppercase())
        && number.len() == digits
        && number.bytes().all(|b| b.is_ascii_digit())
}

pub type Parsed = Result<(Marker, Option<Suite>), ()>;

/// The marker written in a comment; `None` when the text is not a marker at all.
pub fn parse(text: &str) -> Option<Parsed> {
    let text = text.trim();
    let (bug, mut rest) = match text.strip_prefix("req:") {
        Some(rest) => (false, rest.to_owned()),
        None => (true, text.strip_prefix("bug:")?.to_owned()),
    };
    let mut suite = None;
    if let Some(start) = rest.find("suite:") {
        let after = rest[start + "suite:".len()..].trim_start();
        let end = after
            .find(|c: char| c.is_whitespace() || c == ',' || c == ';')
            .unwrap_or(after.len());
        suite = match &after[..end] {
            "nightly" => Some(Suite::Nightly),
            "weekly" => Some(Suite::Weekly),
            "release" => Some(Suite::Release),
            _ => return Some(Err(())),
        };
        rest = format!("{}{}", &rest[..start], &after[end..]);
    }
    let rest = rest.trim().trim_end_matches([',', ';']).trim_end();
    let marker = if bug {
        rest.strip_prefix('#')
            .and_then(|number| number.parse().ok())
            .map(Marker::Bug)
    } else {
        rest.split(',')
            .map(
                |entry| match entry.split_whitespace().collect::<Vec<_>>()[..] {
                    [id] if is_identifier(id) => Some((id.to_owned(), None)),
                    [id, "AC", number] if is_identifier(id) => number
                        .parse()
                        .ok()
                        .filter(|number| *number > 0)
                        .map(|number| (id.to_owned(), Some(number))),
                    _ => None,
                },
            )
            .collect::<Option<Vec<_>>>()
            .map(Marker::Requirements)
    };
    Some(marker.map(|marker| (marker, suite)).ok_or(()))
}

/// A marker comment in a source file.
pub struct Found {
    pub line: usize,
    pub parsed: Parsed,
    /// The test below the marker; `None` when the marker is not above a test.
    pub test: Option<Test>,
}

#[derive(Clone, Copy)]
pub struct Test {
    pub line: usize,
    pub disabled: bool,
}

/// First and last line from which comments belong to a test.
struct Definition {
    /// The function name in Rust, the title in the office tests.
    name: String,
    start: usize,
    test: Test,
}

fn definitions(tokens: &[Token], language: Language) -> Vec<Definition> {
    match language {
        Language::Rust => rust_tests(tokens),
        Language::TypeScript => office_tests(tokens),
    }
}

pub fn test_names(source: &str, language: Language) -> Vec<String> {
    definitions(&lex(source, language), language)
        .into_iter()
        .map(|definition| definition.name)
        .collect()
}

pub fn scan(source: &str, language: Language) -> Vec<Found> {
    let tokens = lex(source, language);
    // Lines that continue a string are data, not comments.
    let quoted: BTreeSet<usize> = tokens
        .iter()
        .filter(|token| token.kind == Kind::Text)
        .flat_map(|token| token.line + 1..=token.line + token.text.matches('\n').count())
        .collect();
    let lines: Vec<&str> = source.lines().collect();
    let comment = |line: usize| {
        let text = lines.get(line.checked_sub(1)?)?.trim().strip_prefix("//")?;
        (!quoted.contains(&line)).then(|| text.trim_start_matches(['/', '!']))
    };
    let mut found: Vec<Found> = (1..=lines.len())
        .filter_map(|line| {
            let parsed = parse(comment(line)?)?;
            Some(Found {
                line,
                parsed,
                test: None,
            })
        })
        .collect();
    for definition in definitions(&tokens, language) {
        let mut first = definition.start;
        while comment(first - 1).is_some_and(|text| !is_disabled_code(text)) {
            first -= 1;
        }
        for marker in &mut found {
            if (first..=definition.test.line).contains(&marker.line) {
                marker.test = Some(definition.test);
            }
        }
    }
    found
}

/// A test in a comment keeps its own marker, which must not pass to the next test.
fn is_disabled_code(comment: &str) -> bool {
    let text = comment.trim_start();
    let text = text.strip_prefix("pub ").unwrap_or(text);
    let text = text.strip_prefix("async ").unwrap_or(text);
    ["#[", "fn ", "test(", "test.", "it(", "it.", "describe("]
        .iter()
        .any(|start| text.starts_with(start))
}

/// Whether a `cfg` predicate holds when tests are built; `None` when it depends on the platform
/// or on a feature.
fn cfg_value(tokens: &[Token]) -> Option<bool> {
    let name = tokens.first()?;
    if name.is("test") || name.is("true") {
        return Some(true);
    }
    if name.is("false") {
        return Some(false);
    }
    if !tokens.get(1).is_some_and(|t| t.is("(")) {
        return None;
    }
    let inner = &tokens[2..closing(tokens, 1).max(2)];
    let mut values = arguments(inner).into_iter().map(cfg_value);
    match name.text.as_str() {
        "not" => values.next()?.map(|value| !value),
        "any" => values.try_fold(false, |found, value| match value {
            Some(true) => Some(true),
            other => other.map(|_| found),
        }),
        "all" => {
            let values: Vec<_> = values.collect();
            if values.contains(&Some(false)) {
                Some(false)
            } else {
                values.into_iter().collect::<Option<Vec<_>>>().map(|_| true)
            }
        }
        _ => None,
    }
}

/// Whether the attribute between the brackets removes its item from every test build.
fn never_built(attribute: &[Token]) -> bool {
    attribute.first().is_some_and(|t| t.is("cfg"))
        && attribute.get(2..).and_then(cfg_value) == Some(false)
}

/// The last token of the item that starts at `index`.
fn item_end(tokens: &[Token], mut index: usize) -> usize {
    while let Some(token) = tokens.get(index) {
        if token.is("{") {
            return closing(tokens, index);
        }
        // A closing brace ends a field or a variant at the end of its surroundings.
        if token.is(";") || token.is("}") {
            break;
        }
        if token.is("(") || token.is("[") {
            index = closing(tokens, index);
        }
        index += 1;
    }
    index
}

/// Token ranges that a `cfg` attribute keeps out of the test build.
// shortcut: a file of a removed `mod name;` is still read; follow module paths when one appears.
fn removed_ranges(tokens: &[Token]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut braces = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        if token.is("{") {
            braces.push(index);
        } else if token.is("}") {
            braces.pop();
        }
        if !token.is("#") {
            continue;
        }
        let inner = tokens.get(index + 1).is_some_and(|t| t.is("!"));
        let bracket = index + 1 + usize::from(inner);
        if !tokens.get(bracket).is_some_and(|t| t.is("[")) {
            continue;
        }
        let end = closing(tokens, bracket);
        if !never_built(&tokens[bracket + 1..end.max(bracket + 1)]) {
            continue;
        }
        found.push(match (inner, braces.last()) {
            (false, _) => (index, item_end(tokens, end + 1)),
            (true, Some(&open)) => (open, closing(tokens, open)),
            (true, None) => (0, tokens.len()),
        });
    }
    found
}

/// `#[test]` functions, also of test runtimes such as `#[tokio::test]`, and fuzz targets.
fn rust_tests(tokens: &[Token]) -> Vec<Definition> {
    let removed = removed_ranges(tokens);
    let is_removed = |index| {
        removed
            .iter()
            .any(|(first, last)| (*first..=*last).contains(&index))
    };
    let mut found = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if tokens[index].is("fuzz_target") && tokens.get(index + 1).is_some_and(|t| t.is("!")) {
            let line = tokens[index].line;
            found.push(Definition {
                name: tokens[index].text.clone(),
                start: line,
                test: Test {
                    line,
                    disabled: is_removed(index),
                },
            });
        }
        let start = index;
        let (mut test, mut disabled) = (false, false);
        while tokens.get(index).is_some_and(|t| t.is("#"))
            && tokens.get(index + 1).is_some_and(|t| t.is("["))
        {
            let end = closing(tokens, index + 1);
            let body = &tokens[index + 2..end.max(index + 2)];
            let path = body.split(|t| t.is("(") || t.is("=")).next();
            test |= path.and_then(<[Token]>::last).is_some_and(|t| t.is("test"));
            disabled |= body.first().is_some_and(|t| t.is("ignore"))
                || body.first().is_some_and(|t| t.is("cfg_attr"))
                    && body.iter().any(|t| t.is("ignore"));
            index = end + 1;
        }
        if index == start {
            index += 1;
        } else if test {
            let function = tokens[index..].windows(2).find(|pair| pair[0].is("fn"));
            let line = function.map_or(tokens[start].line, |pair| pair[0].line);
            found.push(Definition {
                name: function.map_or_else(String::new, |pair| pair[1].text.clone()),
                start: tokens[start].line,
                test: Test {
                    line,
                    disabled: disabled || is_removed(start),
                },
            });
        }
    }
    found
}

/// A `test`, `it`, or `describe` call: the tokens it spans, and whether it is skipped.
struct Block {
    title: String,
    first: usize,
    last: usize,
    is_test: bool,
    disabled: bool,
}

const ROOTS: [&str; 6] = ["test", "it", "describe", "xit", "xtest", "xdescribe"];
const MODIFIERS: [&str; 16] = [
    "describe",
    "only",
    "skip",
    "fixme",
    "todo",
    "fails",
    "fail",
    "slow",
    "serial",
    "parallel",
    "concurrent",
    "sequential",
    "each",
    "for",
    "skipIf",
    "runIf",
];

/// Calls of Vitest and Playwright. A skip that depends on a condition keeps the test.
fn office_tests(tokens: &[Token]) -> Vec<Definition> {
    let mut blocks = Vec::new();
    // Token positions of `test.skip()` and `test.fixme()`, which disable what surrounds them.
    let mut switches = Vec::new();
    for (first, root) in tokens.iter().enumerate() {
        let qualified = first > 0 && {
            let before = &tokens[first - 1];
            before.is(".") || before.is("?.") || before.is("function")
        };
        if root.kind != Kind::Word || qualified || !ROOTS.contains(&root.text.as_str()) {
            continue;
        }
        let mut chain = Vec::new();
        let mut open = first + 1;
        while tokens.get(open).is_some_and(|t| t.is("."))
            && let Some(name) = tokens.get(open + 1)
        {
            chain.push(name.text.as_str());
            open += 2;
        }
        if !chain.iter().all(|name| MODIFIERS.contains(name)) {
            continue;
        }
        let has = |name: &str| chain.contains(&name);
        let mut disabled = root.text.starts_with('x') || has("skip") || has("fixme") || has("todo");
        // `.each`, `.for`, `.skipIf`, and `.runIf` take their own argument before the call.
        if has("each") || has("for") || has("skipIf") || has("runIf") {
            if tokens.get(open).is_some_and(|t| t.is("(")) {
                let end = closing(tokens, open);
                let argument: String = tokens[open + 1..end]
                    .iter()
                    .map(|t| t.text.as_str())
                    .collect();
                disabled |=
                    has("skipIf") && argument == "true" || has("runIf") && argument == "false";
                open = end + 1;
            } else if tokens.get(open).is_some_and(|t| t.kind == Kind::Text) {
                open += 1;
            }
        }
        if !tokens.get(open).is_some_and(|t| t.is("(")) {
            continue;
        }
        let last = closing(tokens, open);
        let arguments = arguments(&tokens[open + 1..last.max(open + 1)]);
        let titled = arguments
            .first()
            .is_some_and(|a| a.first().is_some_and(|t| t.kind == Kind::Text));
        let with_body = arguments.len() > 1
            && arguments
                .last()
                .is_some_and(|a| a.iter().any(|t| t.is("=>") || t.is("function")));
        if !titled && !with_body {
            let unconditional = arguments
                .first()
                .is_none_or(|a| a.first().is_some_and(|t| t.is("true")));
            if (has("skip") || has("fixme")) && unconditional {
                switches.push(first);
            }
            continue;
        }
        disabled |= arguments.last().is_some_and(|a| skips_itself(a));
        // Vitest options such as `{ skip: true }`.
        disabled |= arguments.iter().any(|a| {
            a.first().is_some_and(|t| t.is("{"))
                && a.windows(3).any(|w| {
                    (w[0].is("skip") || w[0].is("todo")) && w[1].is(":") && w[2].is("true")
                })
        });
        blocks.push(Block {
            title: arguments
                .first()
                .and_then(|a| a.first())
                .map_or_else(String::new, |t| t.text.clone()),
            first,
            last,
            is_test: !has("describe") && !root.text.ends_with("describe"),
            disabled,
        });
    }
    let mut file_disabled = false;
    for position in switches {
        let innermost = blocks
            .iter_mut()
            .filter(|b| b.first < position && position < b.last)
            .max_by_key(|b| b.first);
        match innermost {
            Some(block) => block.disabled = true,
            None => file_disabled = true,
        }
    }
    blocks
        .iter()
        .filter(|block| block.is_test)
        .map(|block| {
            let line = tokens[block.first].line;
            let disabled = file_disabled
                || blocks
                    .iter()
                    .any(|b| b.disabled && b.first <= block.first && block.first <= b.last);
            Definition {
                name: block.title.clone(),
                start: line,
                test: Test { line, disabled },
            }
        })
        .collect()
}

/// A Vitest callback that always calls the `skip` of its context.
// shortcut: a skip after `if (x)` without braces or in a line without `;` before it counts as
// conditional; parse statements when that form appears.
fn skips_itself(callback: &[Token]) -> bool {
    let Some(arrow) = callback.iter().position(|t| t.is("=>")) else {
        return false;
    };
    let parameters = &callback[..arrow];
    let destructured =
        parameters.iter().any(|t| t.is("{")) && parameters.iter().any(|t| t.is("skip"));
    let context = parameters
        .iter()
        .find(|t| t.kind == Kind::Word && !t.is("async"));
    let body = &callback[arrow + 1..];
    let mut depth = 0usize;
    for (index, token) in body.iter().enumerate() {
        if token.is("{") {
            depth += 1;
        } else if token.is("}") {
            depth = depth.saturating_sub(1);
        }
        if !token.is("skip") || !body.get(index + 1).is_some_and(|t| t.is("(")) || depth > 1 {
            continue;
        }
        let member = index >= 2 && body[index - 1].is(".");
        let start = match context {
            _ if destructured && !(index > 0 && body[index - 1].is(".")) => index,
            Some(name) if member && body[index - 2].is(&name.text) => index - 2,
            _ => continue,
        };
        let direct = body[..start]
            .last()
            .is_none_or(|t| t.is("{") || t.is(";") || t.is("}") || t.is("await"));
        // A note, `true`, or nothing; anything else is a condition.
        let always = body
            .get(index + 2)
            .is_some_and(|t| t.is(")") || t.is("true") || t.kind == Kind::Text);
        if direct && always {
            return true;
        }
    }
    false
}

/// The arguments of a call, split at the commas of its own level.
fn arguments(tokens: &[Token]) -> Vec<&[Token]> {
    let mut found = Vec::new();
    let (mut start, mut index) = (0, 0);
    while index < tokens.len() {
        if tokens[index].is("(") || tokens[index].is("[") || tokens[index].is("{") {
            index = closing(tokens, index);
        } else if tokens[index].is(",") {
            found.push(&tokens[start..index]);
            start = index + 1;
        }
        index += 1;
    }
    if start < tokens.len() {
        found.push(&tokens[start..]);
    }
    found
}
