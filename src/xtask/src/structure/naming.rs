//! Names of tracked files and folders: form, extension, internal labels, and portability.

use std::collections::HashMap;

use super::repository::{DATA_FOLDERS, Report, Repository};

const MAXIMUM_PATH_LENGTH: usize = 180;
const EXTENSIONS: [&str; 11] = [
    "md", "rs", "ts", "toml", "json", "mmd", "html", "css", "sh", "yml", "js",
];
const SUFFIXES: [&str; 3] = ["test", "config", "d"];
/// Names that a tool or a format requires.
const REQUIRED_NAMES: [&str; 11] = [
    "Cargo.toml",
    "Cargo.lock",
    "README.md",
    "CONTRIBUTING.md",
    "CHANGELOG.md",
    "LICENSE",
    "SECURITY.md",
    "AGENTS.md",
    "CLAUDE.md",
    "SKILL.md",
    "ISSUE_TEMPLATE",
];
/// The only places of names that start with a dot; `.gitkeep` may be anywhere.
const DOT_PATHS: [&str; 8] = [
    ".cargo",
    ".claude",
    ".claude-plugin",
    ".github",
    ".gitattributes",
    ".gitignore",
    "plugins/argani/.claude-plugin",
    "src/.cargo",
];
const LABELLED_FOLDERS: [&str; 3] = ["src/tests/", "sample-projects/", "plugins/argani/evals/"];
const LABEL_WORDS: [&str; 12] = [
    "round", "step", "case", "test", "task", "fix", "tmp", "temp", "draft", "new", "old", "final",
];
/// Artifact files of a task, without extension: the names of the artifact fixture folders.
const ARTIFACT_KINDS: [&str; 20] = [
    "request",
    "intent",
    "spec",
    "verification",
    "plan",
    "build",
    "checklists",
    "review",
    "review-human",
    "drift",
    "spec-check",
    "spec-before",
    "verification-before",
    "acceptance",
    "decision",
    "handover",
    "needs-human",
    "cancel",
    "time-limit",
    "revise-note",
];

pub fn check(repository: &Repository, report: &mut Report) {
    let mut lower_case = HashMap::new();
    for path in &repository.files {
        if let Some(reason) = unportable(path) {
            report.add(
                path,
                format!("naming: '{path}' is not portable: {reason}; rename it"),
            );
        }
        if let Some(other) = lower_case.insert(path.to_lowercase(), path) {
            report.add(path, format!("naming: '{path}' differs only in letter case from '{other}'; rename one of them"));
        }
        if LABELLED_FOLDERS
            .iter()
            .any(|folder| path.starts_with(folder))
            && path
                .split('/')
                .skip(1)
                .any(|segment| is_internal_label(base_name(segment)))
        {
            report.add(path, format!("naming: '{path}' uses an internal label as a name; name it after what it contains"));
        }
        form(path, report);
        fixture(path, report);
    }
}

fn base_name(segment: &str) -> &str {
    segment.split('.').next().unwrap_or(segment)
}

fn unportable(path: &str) -> Option<String> {
    if let Some(character) = path
        .chars()
        .find(|c| !(c.is_ascii_alphanumeric() || "-_./".contains(*c)))
    {
        return Some(format!("it contains the character {character:?}"));
    }
    if path.len() > MAXIMUM_PATH_LENGTH {
        return Some(format!(
            "it is longer than {MAXIMUM_PATH_LENGTH} characters"
        ));
    }
    path.split('/').find_map(|segment| {
        let name = base_name(segment).to_ascii_lowercase();
        let numbered = name.len() == 4
            && (name.starts_with("com") || name.starts_with("lpt"))
            && matches!(name.as_bytes()[3], b'1'..=b'9');
        (numbered || ["con", "prn", "aux", "nul"].contains(&name.as_str()))
            .then(|| format!("'{segment}' is a name reserved by Windows"))
    })
}

fn is_internal_label(name: &str) -> bool {
    let digits_at = name
        .find(|c: char| c.is_ascii_digit())
        .unwrap_or(name.len());
    let (word, digits) = name.split_at(digits_at);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    let short = (1..=2).contains(&word.len()) && word.chars().all(|c| c.is_ascii_lowercase());
    let version = word == "v";
    (short && !version) || LABEL_WORDS.contains(&word)
}

fn is_word_list(name: &str, separator: char) -> bool {
    name.split(separator).all(|word| {
        !word.is_empty()
            && word
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
    })
}

/// Whether the entry that ends at segment `index` belongs to Rust code, which uses snake_case.
fn is_rust_code(segments: &[&str], index: usize) -> bool {
    let under = |prefix: &[&str]| index >= prefix.len() && segments.starts_with(prefix);
    let is_file = index + 1 == segments.len();
    let in_crate = segments.starts_with(&["src", "crates"])
        && ((index >= 4 && segments.get(3) == Some(&"src"))
            || (index == 3 && segments[3] == "build.rs"));
    under(&["src", "app"])
        || under(&["src", "xtask", "src"])
        || under(&["src", "tests", "server", "feature"])
        || under(&["src", "tests", "server", "fuzz", "fuzz_targets"])
        || in_crate
        || (is_file && segments == ["src", "build.rs"])
}

fn form(path: &str, report: &mut Report) {
    let segments: Vec<&str> = path.split('/').collect();
    // Segments below a case folder of test data imitate real projects and keep their own form.
    let free_from = DATA_FOLDERS
        .iter()
        .find(|folder| path.starts_with(*folder))
        .map(|folder| folder.matches('/').count());
    for (index, segment) in segments.iter().enumerate() {
        let is_file = index + 1 == segments.len();
        if let Some(root) = free_from {
            // The case folder itself (at `root`) is still checked, its content is not.
            if index > root || (index == root && is_file) {
                break;
            }
        }
        let allowed_dot = segment.starts_with('.')
            && (*segment == ".gitkeep"
                || DOT_PATHS.contains(&segments[..=index].join("/").as_str()));
        if REQUIRED_NAMES.contains(segment) || allowed_dot {
            continue;
        }
        // The cargo-fuzz folder itself is named after its tool.
        let fuzz_targets =
            !is_file && segments[..=index].join("/") == "src/tests/server/fuzz/fuzz_targets";
        let rust = fuzz_targets
            || is_rust_code(&segments, index) && (!is_file || segment.ends_with(".rs"));
        let (name, extension_allowed) = if is_file {
            let parts: Vec<&str> = segment.split('.').collect();
            let allowed = match parts.as_slice() {
                [_, extension] => EXTENSIONS.contains(extension),
                [_, suffix, extension] => {
                    SUFFIXES.contains(suffix) && EXTENSIONS.contains(extension)
                }
                _ => false,
            } && (!segment.ends_with(".js")
                || path.starts_with("src/resources/static/"));
            (parts[0], allowed)
        } else {
            (*segment, true)
        };
        if !extension_allowed {
            report.add(path, format!(
                "naming: '{path}' has an extension that is not allowed here; allowed extensions are .{}; rename it or move it to a folder that allows it",
                EXTENSIONS.join(", .")
            ));
        } else if rust && !is_word_list(name, '_') {
            report.add(path, format!("naming: '{path}' is not snake_case; rename it using lowercase words joined by '_'"));
        } else if !rust && !is_word_list(name, '-') {
            report.add(path, format!("naming: '{path}' is not kebab-case; rename it using lowercase words joined by '-'"));
        }
    }
}

fn fixture(path: &str, report: &mut Report) {
    let Some(inside) = path.strip_prefix("src/tests/server/fixtures/") else {
        return;
    };
    if let [kind, name] = inside.split('/').collect::<Vec<_>>().as_slice()
        && ARTIFACT_KINDS.contains(kind)
        && *name != ".gitkeep"
        && !name.starts_with("valid-")
        && !name.starts_with("invalid-")
    {
        report.add(
            path,
            format!("naming: fixture '{path}' must start with 'valid-' or 'invalid-'; rename it"),
        );
    }
}

#[cfg(test)]
mod tests;
