//! Rules on the Rust sources of the product crates. Test code is not scanned.

use super::docs::resolve;
use super::repository::{Report, Repository};
use super::source::{PathUse, paths, production_tokens};
use super::tokens::{Kind, Token, closing, follows};

const SERVER_FILE: &str = "src/app/office/server.rs";
const LOOPBACK_FILE: &str = "src/app/cli/loopback_client.rs";
const CONTROLLERS: &str = "src/app/office/controllers/";
const HOOK_FOLDER: &str = "src/app/hook/";
const PLATFORM_CRATE: &str = "src/crates/argani-platform/";
/// Crate folder and the only folder it may embed files from.
const EMBED_FOLDERS: [(&str, &str); 4] = [
    (
        "src/crates/argani-core",
        "src/crates/argani-core/resources/templates",
    ),
    (
        "src/crates/argani-messages",
        "src/crates/argani-messages/resources/messages",
    ),
    ("src/crates/argani-platform", ""),
    ("src", "src/public/build"),
];
const EMBED_MACROS: [&str; 3] = ["include_str", "include_bytes", "include"];
const SYSTEM_PATHS: [&[&str]; 6] = [
    &["std", "os", "unix"],
    &["std", "os", "linux"],
    &["std", "os", "macos"],
    &["std", "os", "windows"],
    &["rustix"],
    &["libc"],
];
/// Importing the module itself would hide which system is used.
const SYSTEM_MODULE: [&str; 2] = ["std", "os"];
const SYSTEM_CONDITIONS: [&str; 5] = [
    "unix",
    "windows",
    "target_os",
    "target_family",
    "target_vendor",
];
const SYSTEM_PROGRAMS: [&str; 4] = ["/bin/sh", "sh", "open", "xdg-open"];
/// Event names of Claude Code. Only strings count: a neutral event type may carry the same word.
const HOOK_EVENTS: [&str; 5] = [
    "PreToolUse",
    "PostToolUse",
    "SessionStart",
    "SubagentStart",
    "SubagentStop",
];
/// Field names of the input that Claude Code gives to hooks.
const HOOK_FIELDS: [&str; 8] = [
    "tool_name",
    "tool_input",
    "tool_response",
    "tool_use_id",
    "hook_event_name",
    "transcript_path",
    "agent_transcript_path",
    "stop_hook_active",
];

/// Product sources: the binary crate, the library crates, and their build scripts.
pub fn is_product_source(path: &str) -> bool {
    let in_crate = path
        .strip_prefix("src/crates/")
        .and_then(|rest| rest.split_once('/'))
        .is_some_and(|(_, inside)| inside.starts_with("src/") || inside == "build.rs");
    // shortcut: a test module in its own file is recognised by the name `tests.rs` only.
    path.ends_with(".rs")
        && !path.ends_with("/tests.rs")
        && (path.starts_with("src/app/") || path == "src/build.rs" || in_crate)
}

pub fn check(repository: &Repository, report: &mut Report) {
    for path in repository
        .files
        .iter()
        .filter(|path| is_product_source(path))
    {
        let tokens = production_tokens(&repository.text(path).unwrap_or_default());
        let paths = paths(&tokens);
        embedded_files(path, &tokens, report);
        hook_fields(path, &tokens, report);
        if !path.starts_with(PLATFORM_CRATE) {
            operating_system(path, &tokens, &paths, report);
        }
        if path.starts_with("src/app/") {
            async_runtime(path, &paths, report);
            home_files(path, &paths, report);
            loopback(path, &tokens, &paths, report);
        }
        if path.starts_with(CONTROLLERS) {
            blocking_calls(path, &tokens, &paths, report);
        }
    }
}

fn embedded_files(path: &str, tokens: &[Token], report: &mut Report) {
    let Some((crate_folder, folder)) = EMBED_FOLDERS
        .iter()
        .find(|(crate_folder, _)| path.starts_with(&format!("{crate_folder}/")))
    else {
        return;
    };
    let manifest = format!("{crate_folder}/Cargo.toml");
    let mut judge = |target: Option<String>, line: usize| {
        let inside = target.is_some_and(|target| {
            !folder.is_empty() && (target == *folder || target.starts_with(&format!("{folder}/")))
        });
        if !inside {
            report.add_at(path, line, format!("structure: '{path}:{line}' embeds a file outside the embed folder of its crate ('{folder}'); move the file into that folder"));
        }
    };
    let attributes: Vec<(usize, usize)> = (0..tokens.len())
        .filter(|i| follows(tokens, *i, &["#", "["]) || follows(tokens, *i, &["#", "!", "["]))
        .map(|i| {
            let open = i + 1 + usize::from(tokens[i + 1].is("!"));
            (open, closing(tokens, open))
        })
        .collect();
    for (index, token) in tokens.iter().enumerate() {
        if EMBED_MACROS.contains(&token.text.as_str())
            && token.kind == Kind::Word
            && follows(tokens, index + 1, &["!", "("])
        {
            let arguments = &tokens[index + 3..closing(tokens, index + 2)];
            let texts: Vec<&str> = arguments
                .iter()
                .filter(|t| t.kind == Kind::Text)
                .map(|t| t.text.as_str())
                .collect();
            match (arguments, texts.as_slice()) {
                ([_], [file]) => judge(Some(resolve(path, file)), token.line),
                // Files generated by the build script are not embedded sources.
                (_, texts) if texts.contains(&"OUT_DIR") => {}
                (_, ["CARGO_MANIFEST_DIR", file]) => {
                    judge(
                        Some(resolve(&manifest, file.trim_start_matches('/'))),
                        token.line,
                    );
                }
                _ => judge(None, token.line),
            }
        }
        let in_attribute = attributes
            .iter()
            .any(|(open, close)| (*open..*close).contains(&index));
        if in_attribute && token.is("folder") && follows(tokens, index + 1, &["="]) {
            let target = tokens
                .get(index + 2)
                .filter(|t| t.kind == Kind::Text)
                .map(|t| {
                    let file = t
                        .text
                        .trim_start_matches("$CARGO_MANIFEST_DIR")
                        .trim_start_matches('/');
                    resolve(&manifest, file)
                });
            judge(target, token.line);
        }
    }
}

fn operating_system(path: &str, tokens: &[Token], paths: &[PathUse], report: &mut Report) {
    let mut add = |line: usize, what: &str| {
        report.add_at(path, line, format!("structure: '{path}:{line}' uses '{what}', which depends on the operating system; move it into argani-platform"));
    };
    for used in paths {
        if used.segments == SYSTEM_MODULE {
            add(used.line, "std::os");
        }
        if let Some(prefix) = SYSTEM_PATHS.iter().find(|prefix| used.starts_with(prefix)) {
            add(used.line, &prefix.join("::"));
        }
    }
    for (index, token) in tokens.iter().enumerate() {
        if token.is("pre_exec")
            || token.is("process_group") && index > 0 && tokens[index - 1].is(".")
        {
            add(token.line, &token.text);
        }
        let condition = token.is("cfg") || token.is("cfg_attr") || token.is("cfg_select");
        let open = index
            + if tokens.get(index + 1).is_some_and(|t| t.is("!")) {
                2
            } else {
                1
            };
        if condition && tokens.get(open).is_some_and(|t| t.is("(") || t.is("{")) {
            for word in &tokens[open..closing(tokens, open)] {
                if word.kind == Kind::Word && SYSTEM_CONDITIONS.contains(&word.text.as_str()) {
                    add(word.line, &word.text);
                }
            }
        }
    }
    for used in paths
        .iter()
        .filter(|p| !p.imported && p.segments.ends_with(&["Command".into(), "new".into()]))
    {
        let program = tokens.get(used.end + 1).and_then(|argument| {
            if argument.kind == Kind::Text {
                return Some(argument);
            }
            // A constant of this file that names the program.
            constant(tokens, argument)?
                .iter()
                .find(|t| t.kind == Kind::Text)
        });
        if let Some(program) = program.filter(|t| SYSTEM_PROGRAMS.contains(&t.text.as_str())) {
            add(program.line, &program.text);
        }
    }
}

/// The interface layer reaches the files of the Argani home only through the core.
fn home_files(path: &str, paths: &[PathUse], report: &mut Report) {
    for used in paths {
        let glob = used.starts_with(&["argani_platform", "*"]);
        if glob || used.starts_with(&["argani_platform", "file"]) {
            let line = used.line;
            report.add_at(path, line, format!("structure: '{path}:{line}' uses the file functions of argani-platform in the interface layer; call argani-core instead"));
        }
    }
}

fn async_runtime(path: &str, paths: &[PathUse], report: &mut Report) {
    if path == SERVER_FILE {
        return;
    }
    for used in paths {
        if used.starts_with(&["tokio", "runtime"]) || used.starts_with(&["tokio", "main"]) {
            let line = used.line;
            report.add_at(path, line, format!("structure: '{path}:{line}' creates an async runtime outside {SERVER_FILE}; move it into the server"));
        }
    }
}

fn loopback(path: &str, tokens: &[Token], paths: &[PathUse], report: &mut Report) {
    let connects = paths.iter().filter(|used| {
        !used.imported
            && used.segments.windows(2).any(|pair| {
                pair[0] == "TcpStream" && (pair[1] == "connect" || pair[1] == "connect_timeout")
            })
    });
    for (position, used) in connects.enumerate() {
        let line = used.line;
        let arguments = tokens
            .get(used.end..closing(tokens, used.end) + 1)
            .unwrap_or_default();
        if path != LOOPBACK_FILE || position > 0 {
            report.add_at(path, line, format!("structure: '{path}:{line}' opens a connection outside the single call of {LOOPBACK_FILE}; use the loopback client"));
        } else if !connects_to_loopback(tokens, arguments) {
            report.add_at(path, line, format!("structure: '{path}:{line}' does not connect to a constant 127.0.0.1 address; define the address as a constant and use it"));
        }
    }
}

/// The tokens of `const <name> ...` or `let <name> ...` in this file, up to the semicolon.
fn declaration<'a>(tokens: &'a [Token], keyword: &str, name: &Token) -> Option<&'a [Token]> {
    let start = (0..tokens.len())
        .find(|i| name.kind == Kind::Word && follows(tokens, *i, &[keyword, &name.text]))?;
    let length = tokens[start..].iter().position(|t| t.is(";"))?;
    Some(&tokens[start..start + length])
}

fn constant<'a>(tokens: &'a [Token], name: &Token) -> Option<&'a [Token]> {
    declaration(tokens, "const", name)
}

/// True when the expression holds `127.0.0.1` or `Ipv4Addr::LOCALHOST`, directly or through a constant.
fn is_loopback(tokens: &[Token], expression: &[Token], in_constant: bool) -> bool {
    expression.iter().enumerate().any(|(index, token)| {
        let literal = token.kind == Kind::Text
            && (token.text == "127.0.0.1" || token.text.starts_with("127.0.0.1:"));
        let localhost = token.is("LOCALHOST")
            && index >= 2
            && follows(expression, index - 2, &["Ipv4Addr", "::"]);
        let named = constant(tokens, token)
            // The name itself is skipped, which also ends the recursion.
            .is_some_and(|value| value.len() > 2 && is_loopback(tokens, &value[2..], true));
        localhost || named || (literal && in_constant)
    })
}

fn connects_to_loopback(tokens: &[Token], arguments: &[Token]) -> bool {
    // A literal written at the call is not a constant; one local `let` may hold the address.
    is_loopback(tokens, arguments, false)
        || arguments.iter().any(|argument| {
            declaration(tokens, "let", argument)
                .is_some_and(|value| is_loopback(tokens, &value[2..], false))
        })
}

fn blocking_calls(path: &str, tokens: &[Token], paths: &[PathUse], report: &mut Report) {
    let blocking: Vec<(usize, usize)> = tokens
        .iter()
        .enumerate()
        .filter(|(index, token)| token.is("spawn_blocking") && follows(tokens, index + 1, &["("]))
        .map(|(index, _)| (index, closing(tokens, index + 1)))
        .collect();
    for used in paths {
        // Functions are snake_case: an UpperCamelCase name is a variant or tuple struct, not a call.
        let called = tokens.get(used.end).is_some_and(|t| t.is("("))
            && used
                .segments
                .last()
                .is_some_and(|name| name.starts_with(|c: char| c.is_lowercase()));
        let wrapped = blocking
            .iter()
            .any(|(open, close)| (*open..*close).contains(&used.start));
        if !used.imported && used.starts_with(&["argani_core"]) && called && !wrapped {
            let line = used.line;
            report.add_at(path, line, format!("structure: '{path}:{line}' calls argani_core outside spawn_blocking; move the call into a spawn_blocking closure"));
        }
    }
}

fn hook_fields(path: &str, tokens: &[Token], report: &mut Report) {
    if path.starts_with(HOOK_FOLDER) {
        return;
    }
    for token in tokens {
        // A JSON pointer such as "/tool_input/file_path" reads the field of its first segment.
        let name = match token.text.strip_prefix('/') {
            Some(pointer) if token.kind == Kind::Text => {
                pointer.split('/').next().unwrap_or(pointer)
            }
            _ => token.text.as_str(),
        };
        let event = token.kind == Kind::Text && HOOK_EVENTS.contains(&name);
        if HOOK_FIELDS.contains(&name) || event {
            let line = token.line;
            report.add_at(path, line, format!("structure: '{path}:{line}' reads the hook input field '{name}'; move it into the hook module"));
        }
    }
}

#[cfg(test)]
mod tests;
