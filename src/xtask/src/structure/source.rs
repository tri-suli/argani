//! Rust source as the checks need it: without test code, and with every path written in full.

use std::collections::HashMap;

use super::tokens::{Kind, Language, Token, closing, lex};

/// Tokens of a Rust file without its `#[cfg(test)]` items and `#[test]` functions.
pub fn production_tokens(source: &str) -> Vec<Token> {
    let tokens = lex(source, Language::Rust);
    let mut kept = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        if let Some(after) = after_test_item(&tokens, index) {
            index = after;
        } else {
            kept.push(tokens[index].clone());
            index += 1;
        }
    }
    kept
}

/// Words that start an item; anything else after a test attribute is a field, variant, or argument.
const ITEM_WORDS: [&str; 16] = [
    "fn",
    "mod",
    "struct",
    "enum",
    "union",
    "impl",
    "use",
    "const",
    "static",
    "type",
    "trait",
    "extern",
    "unsafe",
    "async",
    "let",
    "macro_rules",
];

/// Whether the attribute between the brackets limits its item to test builds.
fn is_test_attribute(attribute: &[Token]) -> bool {
    let body: String = attribute.iter().map(|t| t.text.as_str()).collect();
    body == "test"
        || body == "cfg(test)"
        || body.starts_with("cfg(all(")
            && attribute.iter().any(|t| t.is("test"))
            && !body.contains("not(")
}

/// When attributes that include a test attribute start at `index`, the index after their item.
fn after_test_item(tokens: &[Token], index: usize) -> Option<usize> {
    let mut position = index;
    let mut test = false;
    while tokens.get(position).is_some_and(|t| t.is("#")) {
        let inner = tokens.get(position + 1).is_some_and(|t| t.is("!"));
        let bracket = position + 1 + usize::from(inner);
        if !tokens.get(bracket).is_some_and(|t| t.is("[")) {
            break;
        }
        let end = closing(tokens, bracket);
        if is_test_attribute(&tokens[bracket + 1..end]) {
            // An inner attribute marks the whole file as test code.
            if inner {
                return Some(tokens.len());
            }
            test = true;
        }
        position = end + 1;
    }
    if !test {
        return None;
    }
    let mut word = position;
    if tokens.get(word).is_some_and(|t| t.is("pub")) {
        word += 1;
        if tokens.get(word).is_some_and(|t| t.is("(")) {
            word = closing(tokens, word) + 1;
        }
    }
    let item = tokens
        .get(word)
        .is_some_and(|t| ITEM_WORDS.contains(&t.text.as_str()));
    while position < tokens.len() {
        if tokens[position].is("{") {
            return Some(closing(tokens, position) + 1);
        }
        if tokens[position].is(";") || !item && tokens[position].is(",") {
            return Some(position + 1);
        }
        // The end of the surrounding braces belongs to the enclosing item.
        if tokens[position].is("}") {
            return Some(position);
        }
        if tokens[position].is("(") || tokens[position].is("[") {
            position = closing(tokens, position);
        }
        position += 1;
    }
    Some(tokens.len())
}

pub struct PathUse {
    pub segments: Vec<String>,
    pub line: usize,
    /// Index of the first token of the path.
    pub start: usize,
    /// Index after the last token of the path.
    pub end: usize,
    /// Written in a `use` declaration rather than in code.
    pub imported: bool,
}

impl PathUse {
    pub fn starts_with(&self, prefix: &[&str]) -> bool {
        self.segments.len() >= prefix.len() && self.segments.iter().zip(prefix).all(|(a, b)| a == b)
    }
}

/// Every path of a file: the leaves of its `use` trees, and the paths in code with imported names resolved.
pub fn paths(tokens: &[Token]) -> Vec<PathUse> {
    let mut found = Vec::new();
    let mut aliases = HashMap::new();
    let mut code = Vec::new();
    let mut index = 0;
    while index < tokens.len() {
        let token = &tokens[index];
        if token.is("use") {
            index = use_tree(tokens, index + 1, &[], &mut found, &mut aliases);
        } else if token.kind == Kind::Word {
            let start = index;
            let mut segments = vec![token.text.clone()];
            while tokens.get(index + 1).is_some_and(|t| t.is("::"))
                && tokens.get(index + 2).is_some_and(|t| t.kind == Kind::Word)
            {
                index += 2;
                segments.push(tokens[index].text.clone());
            }
            index += 1;
            code.push(PathUse {
                segments,
                line: token.line,
                start,
                end: index,
                imported: false,
            });
        } else {
            index += 1;
        }
    }
    for mut path in code {
        if let Some(full) = path.segments.first().and_then(|first| aliases.get(first)) {
            let mut segments: Vec<String> = full.clone();
            segments.extend(path.segments.drain(1..));
            path.segments = segments;
        }
        found.push(path);
    }
    found
}

/// Reads one branch of a `use` tree and returns the index after it.
fn use_tree(
    tokens: &[Token],
    mut index: usize,
    prefix: &[String],
    found: &mut Vec<PathUse>,
    aliases: &mut HashMap<String, Vec<String>>,
) -> usize {
    let mut segments = prefix.to_vec();
    let start = index;
    while let Some(token) = tokens.get(index) {
        if token.is("{") {
            let end = closing(tokens, index);
            index += 1;
            while index < end {
                index = use_tree(tokens, index, &segments, found, aliases);
                if tokens.get(index).is_some_and(|t| t.is(",")) {
                    index += 1;
                }
            }
            return end + 1;
        }
        if token.is("::") {
            index += 1;
            continue;
        }
        if !(token.kind == Kind::Word || token.is("*")) || token.is("as") {
            break;
        }
        // `self` inside braces stands for the prefix itself.
        if !(token.is("self") && !prefix.is_empty()) {
            segments.push(token.text.clone());
        }
        index += 1;
        if !tokens.get(index).is_some_and(|t| t.is("::")) {
            break;
        }
    }
    let mut name = segments.last().cloned();
    if tokens.get(index).is_some_and(|t| t.is("as")) {
        name = tokens.get(index + 1).map(|t| t.text.clone());
        index += 2;
    }
    if let (Some(name), Some(token)) = (name, tokens.get(start)) {
        // A crate import such as `use serde_json;` must not alias the name to itself twice.
        if segments.len() > 1 {
            aliases.insert(name, segments.clone());
        }
        found.push(PathUse {
            segments,
            line: token.line,
            start,
            end: index,
            imported: true,
        });
    }
    index
}
