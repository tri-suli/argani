//! The office frontend: TypeScript conventions, markup, build configuration, and the browser check.
//! Every rule applies as soon as the file it reads exists.

use std::collections::BTreeSet;
use std::ops::RangeInclusive;

use serde_json::Value;

use super::docs::resolve;
use super::repository::{Report, Repository};
use super::tokens::{Kind, Language, Token, closing, follows, lex};

const SOURCES: &str = "src/resources/js/";
const TYPES: &str = "src/resources/js/types/";
const CONSTANTS: &str = "src/resources/js/constants/";
const WEB_TESTS: &str = "src/tests/web/";
const VITE_CONFIG: &str = "src/vite.config.ts";
const BROWSER_CHECK: &str = "src/resources/static/browser-check.js";
const VIEWS: &str = "src/resources/views/";
const COMPARISONS: [&str; 8] = ["===", "!==", "==", "!=", "<", "<=", ">", ">="];
const MODEL_EXTENSIONS: [&str; 17] = [
    "glb", "gltf", "fbx", "obj", "dae", "ktx2", "basis", "dds", "hdr", "exr", "png", "jpg", "jpeg",
    "webp", "avif", "tga", "bmp",
];
/// Minimum browser versions, as named in the fixed messages and in the build target.
const MINIMUM_BROWSERS: [(&str, &str); 4] = [
    ("Chrome", "111"),
    ("Edge", "111"),
    ("Firefox", "128"),
    ("Safari", "16.4"),
];
/// Start of the fixed "browser too old" message in each language.
const OLD_BROWSER_MESSAGES: [&str; 2] = ["Your browser is too old", "Browser Anda terlalu lama"];

pub fn check(repository: &Repository, report: &mut Report) {
    models(repository, report);
    for path in repository.files_in("src/resources/js/", ".ts") {
        let tokens = typescript(repository, path);
        declarations(path, &tokens, report);
        imports(path, &tokens, report);
        exports(path, &tokens, report);
        literals(path, &tokens, report);
    }
    for path in repository.files_in(WEB_TESTS, ".ts") {
        imports(path, &typescript(repository, path), report);
    }
    configuration(repository, report);
    for path in repository.files_in(VIEWS, ".html") {
        markup(path, &repository.text(path).unwrap_or_default(), report);
    }
    browser_check(repository, report);
    browser_versions(repository, report);
}

fn typescript(repository: &Repository, path: &str) -> Vec<Token> {
    lex(
        &repository.text(path).unwrap_or_default(),
        Language::TypeScript,
    )
}

fn models(repository: &Repository, report: &mut Report) {
    for path in &repository.files {
        let in_frontend = path.starts_with("src/resources/") || path.starts_with("src/public/");
        let model = path.rsplit_once('.').is_some_and(|(_, extension)| {
            MODEL_EXTENSIONS.contains(&extension.to_lowercase().as_str())
        });
        if in_frontend && model {
            report.add(path, format!("structure: '{path}' is a 3D model or texture file; version 1.0.0 builds its scene in code under {SOURCES}"));
        }
    }
}

/// Brace depth before each token.
fn depths(tokens: &[Token]) -> Vec<usize> {
    let mut depth = 0usize;
    tokens
        .iter()
        .map(|token| {
            if token.is("}") {
                depth = depth.saturating_sub(1);
            }
            let current = depth;
            if token.is("{") {
                depth += 1;
            }
            current
        })
        .collect()
}

fn declarations(path: &str, tokens: &[Token], report: &mut Report) {
    let depths = depths(tokens);
    for (index, token) in tokens.iter().enumerate() {
        let (name, next) = (tokens.get(index + 1), tokens.get(index + 2));
        let named = name.is_some_and(|t| t.kind == Kind::Word);
        // `import type {` and `export type {` are followed by a brace, not by a name.
        let type_declaration = named
            && (token.is("interface")
                || token.is("type") && next.is_some_and(|t| t.is("=") || t.is("<")));
        if type_declaration && !path.starts_with(TYPES) && !path.ends_with(".d.ts") {
            let line = token.line;
            report.add_at(path, line, format!("office: '{path}:{line}' declares a type outside resources/js/types/; move it to resources/js/types/<topic>.ts"));
        }
        if token.is("const")
            && depths[index] == 0
            && !path.starts_with(CONSTANTS)
            && is_value_constant(&tokens[index..])
        {
            let line = token.line;
            report.add_at(path, line, format!("office: '{path}:{line}' declares a module-level constant outside resources/js/constants/; move it to resources/js/constants/<topic>.ts"));
        }
    }
}

/// Whether the value of a `const` is a literal, an object literal, or an array literal.
fn is_value_constant(tokens: &[Token]) -> bool {
    let mut index = 1;
    // Skip the name and its type annotation, which may contain brackets.
    while index < tokens.len() && !tokens[index].is("=") && !tokens[index].is(";") {
        if tokens[index].is("{") || tokens[index].is("(") || tokens[index].is("[") {
            index = closing(tokens, index);
        }
        index += 1;
    }
    let Some(value) = tokens.get(index + 1) else {
        return false;
    };
    matches!(value.kind, Kind::Text | Kind::Number)
        || ["{", "[", "-", "true", "false", "null", "/regex/"]
            .iter()
            .any(|text| value.is(text))
}

fn imports(path: &str, tokens: &[Token], report: &mut Report) {
    for (index, token) in tokens.iter().enumerate() {
        let specifier = if token.is("from") || token.is("import") {
            let skip = usize::from(tokens.get(index + 1).is_some_and(|t| t.is("(")));
            tokens
                .get(index + 1 + skip)
                .filter(|t| t.kind == Kind::Text)
        } else {
            None
        };
        let Some(specifier) = specifier.filter(|s| s.text.starts_with('.')) else {
            continue;
        };
        let target = format!("{}/", resolve(path, &specifier.text));
        if let Some(module) = target.strip_prefix(SOURCES) {
            let (line, module) = (specifier.line, module.trim_end_matches('/'));
            report.add_at(path, line, format!("office: '{path}:{line}' imports from resources/js without the '@/' alias; import it as '@/{module}'"));
        }
    }
}

fn exports(path: &str, tokens: &[Token], report: &mut Report) {
    let depths = depths(tokens);
    for (index, token) in tokens.iter().enumerate() {
        if token.is("export") && depths[index] == 0 && !is_final_export(&tokens[index..]) {
            let line = token.line;
            report.add_at(path, line, format!("office: '{path}:{line}' exports before the end of the file; move the export to the last line"));
        }
    }
}

/// Whether the tokens are exactly `export default X;`, `export { ... };`, or `export type { ... };`.
fn is_final_export(tokens: &[Token]) -> bool {
    let mut end = if follows(tokens, 1, &["default"]) {
        let name = tokens.get(2).is_some_and(|t| t.kind == Kind::Word);
        if !name {
            return false;
        }
        3
    } else {
        let open = 1 + usize::from(follows(tokens, 1, &["type"]));
        if !follows(tokens, open, &["{"]) {
            return false;
        }
        closing(tokens, open) + 1
    };
    if follows(tokens, end, &["from"]) {
        end += 2;
    }
    end += usize::from(follows(tokens, end, &[";"]));
    end >= tokens.len()
}

fn literals(path: &str, tokens: &[Token], report: &mut Report) {
    if path.starts_with(CONSTANTS) || path.ends_with(".d.ts") {
        return;
    }
    let is_literal = |index: usize| {
        tokens.get(index).is_some_and(|t| {
            matches!(t.kind, Kind::Text | Kind::Number)
                || t.is("-")
                    && tokens
                        .get(index + 1)
                        .is_some_and(|n| n.kind == Kind::Number)
        })
    };
    let typeof_switches: Vec<(usize, usize)> = (0..tokens.len())
        .filter(|i| follows(tokens, *i, &["switch", "(", "typeof"]))
        .map(|i| {
            let body = closing(tokens, i + 1) + 1;
            (body, closing(tokens, body))
        })
        .collect();
    let arguments = type_arguments(tokens);
    for (index, token) in tokens.iter().enumerate() {
        let compares =
            token.kind == Kind::Punctuation && COMPARISONS.contains(&token.text.as_str());
        let flagged = if compares {
            let left = index > 0 && matches!(tokens[index - 1].kind, Kind::Text | Kind::Number);
            let right = is_literal(index + 1);
            let generic = arguments.iter().any(|range| range.contains(&index));
            (left || right) && !generic && !compares_typeof(tokens, index)
        } else {
            token.is("case")
                && is_literal(index + 1)
                && !typeof_switches
                    .iter()
                    .any(|(start, end)| (*start..*end).contains(&index))
        };
        if flagged {
            let line = token.line;
            report.add_at(path, line, format!("office: '{path}:{line}' compares against a literal; define a named constant in resources/js/constants/"));
        }
    }
}

/// The `<...>` ranges that are type arguments and not comparisons.
fn type_arguments(tokens: &[Token]) -> Vec<RangeInclusive<usize>> {
    (1..tokens.len())
        .filter(|open| tokens[*open].is("<") && tokens[open - 1].kind == Kind::Word)
        .filter_map(|open| Some(open..=type_arguments_end(tokens, open)?))
        .collect()
}

/// The closing `>` of the `<` at `open`, when only type syntax lies between them.
fn type_arguments_end(tokens: &[Token], open: usize) -> Option<usize> {
    let (mut angles, mut braces) = (0i32, 0i32);
    for (index, token) in tokens.iter().enumerate().skip(open) {
        if matches!(token.kind, Kind::Punctuation) {
            match token.text.as_str() {
                "<" => angles += 1,
                ">" => angles -= 1,
                ">>" => angles -= 2,
                "{" => braces += 1,
                "}" => braces -= 1,
                "|" | "&" | "," | "." | "[" | "]" => {}
                ":" | ";" if braces > 0 => {}
                _ => return None,
            }
        }
        if braces < 0 {
            return None;
        }
        if angles <= 0 {
            // `a < 3, b > 1` reads like type arguments but compares both sides.
            // shortcut: `a < 3, b > c` still passes as type arguments, a TypeScript parser is needed to tell.
            let compares = tokens
                .get(index + 1)
                .is_some_and(|t| matches!(t.kind, Kind::Text | Kind::Number));
            return (!compares).then_some(index);
        }
    }
    None
}

/// Whether one side of the comparison at `index` is a `typeof` result.
fn compares_typeof(tokens: &[Token], index: usize) -> bool {
    if tokens.get(index + 1).is_some_and(|t| t.is("typeof")) {
        return true;
    }
    // Walk back over the left operand: names, member access, and bracketed parts.
    let mut depth = 0usize;
    for token in tokens[..index].iter().rev() {
        if token.is(")") || token.is("]") {
            depth += 1;
        } else if token.is("(") || token.is("[") {
            if depth == 0 {
                return false;
            }
            depth -= 1;
        } else if token.is("typeof") {
            return true;
        } else if depth == 0 && token.kind == Kind::Punctuation && !token.is(".") && !token.is("?.")
        {
            return false;
        }
    }
    false
}

fn configuration(repository: &Repository, report: &mut Report) {
    let sets = |path: &str, key: &str| {
        let tokens = typescript(repository, path);
        (0..tokens.len()).any(|i| tokens[i].text == key && follows(&tokens, i + 1, &[":", "true"]))
    };
    if repository.has(VITE_CONFIG) && !sets(VITE_CONFIG, "emptyOutDir") {
        report.add(VITE_CONFIG, format!("office: {VITE_CONFIG} does not set build.emptyOutDir to true; set it so stale build files are removed"));
    }
    if repository.has("src/tsconfig.json") && !sets("src/tsconfig.json", "strict") {
        report.add("src/tsconfig.json", "structure: 'src/tsconfig.json' does not set strict to true; set compilerOptions.strict".into());
    }
    package(repository, report);
}

fn package(repository: &Repository, report: &mut Report) {
    let Some(text) = repository.text("src/package.json") else {
        return;
    };
    let path = "src/package.json";
    let Ok(package) = serde_json::from_str::<Value>(&text) else {
        report.add(
            path,
            format!("structure: '{path}' is not readable JSON; fix it"),
        );
        return;
    };
    for section in [
        "dependencies",
        "devDependencies",
        "optionalDependencies",
        "peerDependencies",
    ] {
        for (name, source) in package[section].as_object().into_iter().flatten() {
            let source = source.as_str().unwrap_or_default();
            if source.contains("://") || source.starts_with("git@") || source.starts_with("github:")
            {
                report.add(
                    path,
                    format!(
                        "structure: '{path}' takes '{name}' from a URL; use a registry version"
                    ),
                );
            }
        }
    }
    let pinned = toml::from_str::<toml::Table>(include_str!("../../data/tool-versions.toml"))
        .ok()
        .and_then(|table| table.get("node")?.as_str().map(str::to_owned));
    let major = pinned
        .as_deref()
        .and_then(|version| version.split('.').next());
    let engines = package["engines"]["node"].as_str().unwrap_or_default();
    if !major.is_some_and(|major| engines.contains(major)) {
        report.add(path, format!("structure: '{path}' has no engines.node that matches tool-versions.toml; add the pinned major version"));
    }
}

struct Attribute<'a> {
    element: &'a str,
    name: &'a str,
    value: &'a str,
    line: usize,
}

/// The attributes of every start tag, outside comments.
fn attributes(html: &str) -> Vec<Attribute<'_>> {
    let mut found = Vec::new();
    let mut rest = html;
    let line_of = |part: &str| html[..html.len() - part.len()].matches('\n').count() + 1;
    while let Some(start) = rest.find('<') {
        rest = &rest[start + 1..];
        if let Some(comment) = rest.strip_prefix("!--") {
            rest = comment.split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        if !rest.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .unwrap_or(rest.len());
        let (element, mut inside) = rest.split_at(end);
        loop {
            inside = inside.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            if inside.is_empty() || inside.starts_with('>') {
                break;
            }
            let line = line_of(inside);
            let end = inside
                .find(|c: char| c.is_whitespace() || c == '>' || c == '=')
                .unwrap_or(inside.len())
                .max(1);
            let (name, after) = inside.split_at(end);
            inside = after.trim_start();
            let mut value = "";
            if let Some(after) = inside.strip_prefix('=') {
                let after = after.trim_start();
                let quote = after.chars().next().filter(|c| *c == '"' || *c == '\'');
                (value, inside) = match quote {
                    Some(quote) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
                    None => after.split_at(
                        after
                            .find(|c: char| c.is_whitespace() || c == '>')
                            .unwrap_or(after.len()),
                    ),
                };
            }
            found.push(Attribute {
                element,
                name,
                value,
                line,
            });
        }
        rest = inside;
    }
    found
}

/// Whether an Alpine expression uses syntax that the CSP build cannot evaluate.
fn breaks_csp(expression: &str) -> bool {
    let tokens = lex(expression, Language::TypeScript);
    expression.contains('`')
        || tokens.iter().enumerate().any(|(index, token)| {
            let assignment = ["=", "+=", "-="].iter().any(|operator| token.is(operator));
            let property =
                index >= 2 && tokens[index - 2].is(".") || index >= 1 && tokens[index - 1].is("]");
            token.is("=>") || assignment && property
        })
}

fn markup(path: &str, html: &str, report: &mut Report) {
    for attribute in attributes(html) {
        let line = attribute.line;
        let alpine = attribute.name.starts_with("x-")
            || attribute.name.starts_with('@')
            || attribute.name.starts_with(':');
        let loads = attribute.element == "script" && attribute.name == "src"
            || attribute.element == "link" && attribute.name == "href";
        let problem = if attribute.name == "x-html" {
            Some("uses x-html; render the content in TypeScript instead")
        } else if alpine && breaks_csp(attribute.value) {
            Some(
                "has an Alpine expression that the CSP build cannot evaluate; move the logic into a component",
            )
        } else if loads
            && (attribute.value.starts_with("http:")
                || attribute.value.starts_with("https:")
                || attribute.value.starts_with("//"))
        {
            Some("loads a file from another origin; bundle it from an npm package")
        } else {
            None
        };
        if let Some(problem) = problem {
            report.add_at(path, line, format!("structure: '{path}:{line}' {problem}"));
        }
    }
}

/// The storage keys that `localStorage.getItem` is called with, written directly or through a variable.
fn storage_keys(tokens: &[Token]) -> impl Iterator<Item = &str> {
    (0..tokens.len())
        .filter(|i| follows(tokens, *i, &["getItem", "("]))
        .filter_map(|i| tokens.get(i + 2))
        .filter_map(|key| {
            if key.kind == Kind::Text {
                return Some(key);
            }
            let declared = (0..tokens.len()).find(|i| follows(tokens, *i, &[&key.text, "="]))?;
            tokens.get(declared + 2).filter(|t| t.kind == Kind::Text)
        })
        .map(|token| token.text.as_str())
}

fn browser_check(repository: &Repository, report: &mut Report) {
    if !repository.has(BROWSER_CHECK) {
        return;
    }
    let text = repository.text(BROWSER_CHECK).unwrap_or_default();
    // The file is copied without a transform, so it has to be ES5. The patterns are plain text.
    for (index, line) in text.lines().enumerate() {
        let words: Vec<&str> = line
            .split(|c: char| !c.is_alphanumeric() && c != '_')
            .collect();
        let modern = line.contains("=>")
            || line.contains('`')
            || ["let", "const", "import"]
                .iter()
                .any(|word| words.contains(word));
        if modern {
            let number = index + 1;
            report.add_at(BROWSER_CHECK, number, format!("structure: '{BROWSER_CHECK}:{number}' uses syntax that old browsers cannot run; write it in ES5"));
        }
    }
    let sources: BTreeSet<String> = repository
        .files_in(SOURCES, ".ts")
        .flat_map(|path| typescript(repository, path))
        .filter(|token| token.kind == Kind::Text)
        .map(|token| token.text)
        .collect();
    let tokens = lex(&text, Language::TypeScript);
    let shared = storage_keys(&tokens).any(|key| sources.contains(key));
    if !shared {
        report.add(BROWSER_CHECK, format!("structure: '{BROWSER_CHECK}' does not read the language key of the application; use the same key in both"));
    }
}

fn browser_versions(repository: &Repository, report: &mut Report) {
    if !repository.has(VITE_CONFIG) {
        return;
    }
    let targets: BTreeSet<String> = typescript(repository, VITE_CONFIG)
        .into_iter()
        .filter(|token| token.kind == Kind::Text)
        .map(|token| token.text)
        .collect();
    let expected: Vec<String> = MINIMUM_BROWSERS
        .iter()
        .map(|(browser, version)| format!("{}{version}", browser.to_lowercase()))
        .collect();
    if !expected.iter().all(|target| targets.contains(target)) {
        report.add(VITE_CONFIG, format!("structure: '{VITE_CONFIG}' does not build for the minimum browsers; set build.target to {}", expected.join(", ")));
    }
    let views: String = repository
        .files_in(VIEWS, ".html")
        .filter_map(|path| repository.text(path))
        .collect();
    let views = views.split_whitespace().collect::<Vec<_>>().join(" ");
    for opening in OLD_BROWSER_MESSAGES {
        // The message ends at the closing tag of its element.
        let message = views
            .split_once(opening)
            .and_then(|(_, rest)| rest.split('<').next());
        let complete = message.is_some_and(|message| {
            MINIMUM_BROWSERS
                .iter()
                .all(|(browser, version)| message.contains(&format!("{browser} {version}")))
        });
        if !complete {
            report.add(VIEWS, format!("structure: '{VIEWS}' has no message '{opening}' that names the minimum browser versions; add it"));
        }
    }
}

#[cfg(test)]
mod tests;
