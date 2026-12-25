//! What may be tracked where: root entries, folder contents, required entries, internal documents, local
//! files, build output, `.gitignore`, and the plugin sources.

use std::collections::BTreeSet;

use super::release::source_version;
use super::repository::{Report, Repository};

/// The only tracked entries of the repository root.
const ROOT_ENTRIES: [&str; 18] = [
    ".cargo",
    ".claude",
    ".claude-plugin",
    ".github",
    ".gitattributes",
    ".gitignore",
    "README.md",
    "CONTRIBUTING.md",
    "CHANGELOG.md",
    "LICENSE",
    "SECURITY.md",
    "AGENTS.md",
    "CLAUDE.md",
    "rust-toolchain.toml",
    "docs",
    "plugins",
    "sample-projects",
    "src",
];

/// Folders whose entries form a closed list.
const FOLDERS: [(&str, &str); 21] = [
    (".cargo", "config.toml"),
    (".claude-plugin", "marketplace.json"),
    (".github", "ISSUE_TEMPLATE workflows"),
    ("plugins", "argani"),
    (
        "plugins/argani",
        ".claude-plugin skills agents checklists hooks evals native",
    ),
    ("plugins/argani/.claude-plugin", "plugin.json"),
    (
        "plugins/argani/skills",
        "init factory task board office qa proposal",
    ),
    (
        "plugins/argani/agents",
        "intake.md spec-writer.md builder.md reviewer.md verifier.md approver.md",
    ),
    (
        "plugins/argani/checklists",
        "code.md security.md compliance.md ux.md ui-design.md citation.md format.md",
    ),
    ("plugins/argani/hooks", "hooks.json"),
    (
        "src",
        ".cargo Cargo.toml Cargo.lock build.rs clippy.toml deny.toml package.json package-lock.json tsconfig.json vite.config.ts playwright.config.ts app crates resources public launcher tests xtask target node_modules test-results",
    ),
    ("src/.cargo", "config.toml"),
    ("src/public", "build"),
    ("src/resources", "js views css static"),
    ("src/tests", "server web"),
    ("src/tests/server", "feature fixtures fuzz"),
    ("src/tests/web", "unit integration e2e fixtures"),
    (
        "src/crates/argani-messages/resources/messages",
        "en.json id.json",
    ),
    (
        "src/app/hook/events",
        "mod.rs before_write.rs before_shell.rs agent_start.rs agent_stop.rs after_tool.rs session_start.rs before_read.rs",
    ),
    (
        "src/app/office/controllers",
        "mod.rs page.rs asset.rs health.rs catalog.rs board.rs task.rs task_file.rs round_scopes.rs spec_comparison.rs answer.rs rating.rs shutdown.rs",
    ),
    (
        "src/app/office/middleware",
        "mod.rs host_rule.rs write_rule.rs client_rule.rs security_headers.rs shutdown_gate.rs",
    ),
];

/// Entries that the finished repository must have, unless they are listed as pending.
const REQUIRED: [&str; 63] = [
    ".gitattributes",
    ".gitignore",
    "README.md",
    "CONTRIBUTING.md",
    "CHANGELOG.md",
    "LICENSE",
    "SECURITY.md",
    "AGENTS.md",
    "CLAUDE.md",
    "rust-toolchain.toml",
    ".cargo/config.toml",
    "src/.cargo/config.toml",
    ".claude-plugin/marketplace.json",
    ".github/ISSUE_TEMPLATE/release-checklist.md",
    ".github/workflows/check.yml",
    ".github/workflows/nightly.yml",
    ".github/workflows/release.yml",
    "plugins/argani/.claude-plugin/plugin.json",
    "plugins/argani/hooks/hooks.json",
    "plugins/argani/skills/init/SKILL.md",
    "plugins/argani/skills/factory/SKILL.md",
    "plugins/argani/skills/task/SKILL.md",
    "plugins/argani/skills/board/SKILL.md",
    "plugins/argani/skills/office/SKILL.md",
    "plugins/argani/skills/qa/SKILL.md",
    "plugins/argani/skills/proposal/SKILL.md",
    "plugins/argani/agents/intake.md",
    "plugins/argani/agents/spec-writer.md",
    "plugins/argani/agents/builder.md",
    "plugins/argani/agents/reviewer.md",
    "plugins/argani/agents/verifier.md",
    "plugins/argani/agents/approver.md",
    "plugins/argani/checklists/code.md",
    "plugins/argani/checklists/security.md",
    "plugins/argani/checklists/compliance.md",
    "plugins/argani/checklists/ux.md",
    "plugins/argani/checklists/ui-design.md",
    "plugins/argani/checklists/citation.md",
    "plugins/argani/checklists/format.md",
    "src/app/hook/events/before_write.rs",
    "src/app/hook/events/before_shell.rs",
    "src/app/hook/events/agent_start.rs",
    "src/app/hook/events/agent_stop.rs",
    "src/app/hook/events/after_tool.rs",
    "src/app/hook/events/session_start.rs",
    "src/app/hook/events/before_read.rs",
    "src/crates/argani-messages/resources/messages/en.json",
    "src/crates/argani-messages/resources/messages/id.json",
    "src/package.json",
    "src/package-lock.json",
    "src/tsconfig.json",
    "src/vite.config.ts",
    "src/playwright.config.ts",
    "src/resources/js",
    "src/resources/views",
    "src/resources/css",
    "src/resources/static/browser-check.js",
    "src/tests/server/feature",
    "src/tests/server/fixtures",
    "src/tests/web/unit",
    "src/tests/web/integration",
    "src/tests/web/e2e",
    "src/tests/web/fixtures",
];

const PENDING: &str = include_str!("../../data/pending-components.toml");

/// Path segments that mark internal documents and personal settings.
const INTERNAL_SEGMENTS: [&str; 18] = [
    "prd",
    "plans",
    "planning",
    "roadmap",
    "roadmaps",
    "migration-plan",
    "riset",
    "research",
    "scratch",
    "memory",
    "bootstrap",
    "phase-status",
    ".claude-memory",
    ".superpowers",
    ".playwright-mcp",
    ".idea",
    ".vscode",
    ".zed",
];

const IGNORE_PATTERNS: [&str; 20] = [
    "/src/target/",
    "/src/public/build/",
    "/src/node_modules/",
    "/src/test-results/",
    "/src/tests/server/fuzz/target/",
    "/src/tests/server/fuzz/corpus/",
    "/src/tests/server/fuzz/artifacts/",
    "/src/tests/server/fuzz/coverage/",
    "/plugins/argani/evals/**/results/",
    "/plugins/argani/native/",
    ".env",
    ".claude/settings.local.json",
    "CLAUDE.local.md",
    ".claude-memory",
    ".superpowers/",
    ".playwright-mcp/",
    "plans/",
    ".idea/",
    ".vscode/",
    ".zed/",
];

pub fn check(repository: &Repository, report: &mut Report) {
    entries(repository, report);
    folders(repository, report);
    required(repository, PENDING, report);
    release_has_nothing_pending(repository, PENDING, report);
    for path in &repository.files {
        if is_local_file(path) {
            report.add(path, format!("structure: '{path}' is a local file and must not be tracked; run 'git rm --cached {path}' and keep it in .gitignore"));
        } else if is_internal_document(path) {
            report.add(path, format!("structure: internal document path is not allowed in the repository: '{path}'; keep plans, research, and notes outside the repository"));
        }
        if is_build_output(path) {
            report.add(path, format!("structure: '{path}' is build output and must not be tracked; remove it from git and keep it in .gitignore"));
        }
        plugin_file(repository, path, report);
    }
    gitignore(repository, report);
}

fn entries(repository: &Repository, report: &mut Report) {
    let names: BTreeSet<&str> = repository
        .files
        .iter()
        .filter_map(|path| path.split('/').next())
        .collect();
    for name in names {
        if !ROOT_ENTRIES.contains(&name) {
            report.add(name, format!(
                "structure: unexpected top-level entry '{name}'; allowed entries are {}; move it under docs/ or src/, or remove it",
                ROOT_ENTRIES.join(", ")
            ));
        }
    }
    for path in repository.files_in(".claude/", "") {
        let inside = &path[".claude/".len()..];
        if inside != "settings.json" && !inside.starts_with("rules/") && !is_local_file(path) {
            report.add(path, format!("structure: '{path}' is not allowed in .claude/; keep only settings.json and rules/ there, and keep CLAUDE.md at the repository root"));
        }
    }
}

fn folders(repository: &Repository, report: &mut Report) {
    for (folder, allowed) in FOLDERS {
        let prefix = format!("{folder}/");
        let names: BTreeSet<&str> = repository
            .files_in(&prefix, "")
            .filter_map(|path| path[prefix.len()..].split('/').next())
            .collect();
        let allowed: Vec<&str> = allowed.split_whitespace().collect();
        for name in names.into_iter().filter(|name| !allowed.contains(name)) {
            report.add(&format!("{prefix}{name}"), format!(
                "structure: '{prefix}' has an unexpected entry '{name}'; allowed entries are {}",
                allowed.join(", ")
            ));
        }
    }
}

fn pending_entries(data: &str) -> Option<Vec<String>> {
    let table: toml::Table = toml::from_str(data).ok()?;
    table
        .get("pending")?
        .as_array()?
        .iter()
        .map(|item| item.get("entry")?.as_str().map(str::to_owned))
        .collect()
}

fn required(repository: &Repository, data: &str, report: &mut Report) {
    let Some(pending) = pending_entries(data) else {
        report.add("", "structure: 'src/xtask/data/pending-components.toml' cannot be read; give every [[pending]] item an 'entry'".into());
        return;
    };
    for entry in REQUIRED {
        let folder = format!("{entry}/");
        let present = repository.has(entry) || repository.files_in(&folder, "").next().is_some();
        let listed = pending.iter().any(|item| item == entry);
        if present && listed {
            report.add(entry, format!("structure: 'src/xtask/data/pending-components.toml' still lists '{entry}', which exists; remove the item"));
        }
        if present || listed {
            continue;
        }
        if let Some(event) = entry.strip_prefix("src/app/hook/events/") {
            let event = event.trim_end_matches(".rs");
            report.add(
                entry,
                format!("layout: hook event '{event}' has no file; add {entry}"),
            );
        } else {
            let (folder, name) = entry.rsplit_once('/').unwrap_or((".", entry));
            report.add(entry, format!("structure: '{folder}/' is missing the entry '{name}'; add it or fix the file name"));
        }
    }
}

/// A version without a prerelease suffix is a finished product, where nothing may be left to build.
fn release_has_nothing_pending(repository: &Repository, data: &str, report: &mut Report) {
    let Some(version) = source_version(repository).filter(|version| !version.contains('-')) else {
        return;
    };
    if pending_entries(data).is_some_and(|pending| !pending.is_empty()) {
        report.add("", format!("structure: 'src/xtask/data/pending-components.toml' must be empty for version '{version}'; add the listed entries and remove their items"));
    }
}

fn is_local_file(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    name == ".env" || name == "CLAUDE.local.md" || path == ".claude/settings.local.json"
}

fn is_internal_document(path: &str) -> bool {
    let segments: Vec<&str> = path.split('/').collect();
    segments.iter().enumerate().any(|(index, segment)| {
        // The name without its extension; a leading dot belongs to the name.
        let stem = match segment.get(1..).and_then(|rest| rest.find('.')) {
            Some(dot) => &segment[..dot + 1],
            None => segment,
        }
        .to_ascii_lowercase();
        // `notes` is only reserved at the root and below docs/, because task folders contain `notes/`.
        let reserved_notes = stem == "notes" && (index == 0 || segments[0] == "docs");
        reserved_notes || INTERNAL_SEGMENTS.contains(&stem.as_str())
    })
}

fn is_build_output(path: &str) -> bool {
    let fixed = IGNORE_PATTERNS
        .iter()
        .filter(|pattern| pattern.starts_with('/') && !pattern.contains('*'))
        .any(|pattern| path.starts_with(&pattern[1..]));
    fixed || (path.starts_with("plugins/argani/evals/") && path.contains("/results/"))
}

fn plugin_file(repository: &Repository, path: &str, report: &mut Report) {
    let Some(inside) = path.strip_prefix("plugins/argani/") else {
        return;
    };
    let script_extension = [".sh", ".py", ".js", ".ts"]
        .iter()
        .any(|extension| path.ends_with(extension));
    let shebang = repository
        .text(path)
        .is_some_and(|text| super::language::interpreter(&text).is_some());
    if script_extension || shebang {
        report.add(path, format!("structure: '{path}' is an executable script; plugin logic belongs in the argani binary"));
    }
    if let Some((skill, _)) = inside
        .strip_prefix("skills/")
        .and_then(|rest| rest.split_once('/'))
    {
        let folder = format!("plugins/argani/skills/{skill}");
        if !repository.has(&format!("{folder}/SKILL.md")) {
            report.add(&folder, format!("structure: '{folder}' has no instruction file; add SKILL.md to the skill folder"));
        }
    }
}

fn gitignore(repository: &Repository, report: &mut Report) {
    let text = repository.text(".gitignore").unwrap_or_default();
    let lines: BTreeSet<&str> = text.lines().map(str::trim_end).collect();
    for pattern in IGNORE_PATTERNS {
        if !lines.contains(pattern) {
            report.add(".gitignore", format!("structure: .gitignore is missing the required pattern '{pattern}'; add that line to .gitignore"));
        }
    }
}

#[cfg(test)]
mod tests;
