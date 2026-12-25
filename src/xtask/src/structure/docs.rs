//! Repository documents: diagrams, required content, links, and the repository address.

use super::repository::{Report, Repository};

const REFERENCES: [&str; 2] = [
    "https://claude.com/resources/articles/the-ai-native-sdlc-playbook",
    "https://github.com/zazencodes/zazencodes-season-3/blob/main/src/software-factory-claude-code/README.md",
];
const REQUIRED_COMMANDS: [&str; 2] = ["cargo xtask build", "cargo xtask check"];
const REPOSITORY_OWNER: &str = "tri-suli";
/// The parts of a repository address that precede the owner.
const ADDRESS_PREFIXES: [&str; 2] = ["github.com/", "raw.githubusercontent.com/"];

pub fn check(repository: &Repository, report: &mut Report) {
    for path in repository.files_in("", ".md") {
        markdown(repository, path, report);
    }
    contributing(repository, report);
    instructions(repository, report);
    readme(repository, report);
    address(repository, report);
}

fn markdown(repository: &Repository, path: &str, report: &mut Report) {
    let text = repository.text(path).unwrap_or_default();
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        let block = without_markers(line);
        let fence = block.trim_start_matches(['`', '~']);
        if fence.len() + 3 <= block.len() && fence.trim_start().starts_with("mermaid") {
            report.add_at(path, number, format!("docs: '{path}:{number}' embeds a Mermaid block; save it as a .mmd file under docs/diagrams/"));
        }
        for target in link_targets(line) {
            let file = target.split('#').next().unwrap_or(target);
            if file.ends_with(".mmd")
                && !file.contains("://")
                && !repository.has(&resolve(path, file))
            {
                report.add_at(path, number, format!("docs: '{path}:{number}' links to a missing diagram '{target}'; add the file or fix the link"));
            }
        }
    }
}

/// The line without the quote and list markers that may precede a code fence.
fn without_markers(line: &str) -> &str {
    let mut rest = line.trim_start();
    loop {
        let numbered = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let next = ["- ", "* ", "+ ", ">"]
            .iter()
            .find_map(|marker| rest.strip_prefix(marker))
            .or_else(|| (numbered.len() < rest.len()).then(|| numbered.strip_prefix(". "))?);
        match next {
            Some(next) => rest = next.trim_start(),
            None => return rest,
        }
    }
}

/// Targets of the inline links of one line.
fn link_targets(line: &str) -> impl Iterator<Item = &str> {
    line.split("](")
        .skip(1)
        .filter_map(|rest| rest.split([')', ' ']).next())
}

/// A link target of the file `from`, as a path from the repository root.
pub fn resolve(from: &str, target: &str) -> String {
    let mut segments: Vec<&str> = match target.strip_prefix('/') {
        Some(_) => Vec::new(),
        None => from.split('/').collect(),
    };
    segments.pop();
    for segment in target.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            name => segments.push(name),
        }
    }
    segments.join("/")
}

fn links_to(path: &str, text: &str, wanted: &str) -> bool {
    text.lines()
        .flat_map(link_targets)
        .any(|target| resolve(path, target.split('#').next().unwrap_or(target)) == wanted)
}

fn contributing(repository: &Repository, report: &mut Report) {
    let Some(text) = repository.text("CONTRIBUTING.md") else {
        return;
    };
    for command in REQUIRED_COMMANDS {
        if !text.contains(command) {
            report.add("CONTRIBUTING.md", format!("docs: CONTRIBUTING.md is missing the command '{command}'; document it in the section on building and checking"));
        }
    }
}

fn instructions(repository: &Repository, report: &mut Report) {
    for path in ["AGENTS.md", "CLAUDE.md"] {
        if let Some(text) = repository.text(path)
            && !links_to(path, &text, "CONTRIBUTING.md")
        {
            report.add(
                path,
                format!("docs: '{path}' does not link to CONTRIBUTING.md; add a link to it"),
            );
        }
    }
    if let Some(text) = repository.text("CLAUDE.md")
        && !text.lines().any(|line| line.trim() == "@AGENTS.md")
    {
        report.add(
            "CLAUDE.md",
            "docs: CLAUDE.md does not import AGENTS.md; add the line '@AGENTS.md'".into(),
        );
    }
}

fn readme(repository: &Repository, report: &mut Report) {
    let Some(text) = repository.text("README.md") else {
        return;
    };
    if repository.has("docs/installation.md")
        && !links_to("README.md", &text, "docs/installation.md")
    {
        report.add(
            "README.md",
            "docs: README.md does not link to docs/installation.md; add a link to it".into(),
        );
    }
    // The references are due once the source version is no longer a prerelease.
    let released = super::release::source_version(repository).is_some_and(|v| !v.contains('-'));
    for url in REFERENCES
        .iter()
        .filter(|url| released && !text.contains(*url))
    {
        report.add(
            "README.md",
            format!(
                "docs: README.md is missing the reference '{url}'; add it to the references section"
            ),
        );
    }
}

/// Every address of this repository in user documents and in the marketplace names the same owner.
fn address(repository: &Repository, report: &mut Report) {
    let documents = [
        "README.md",
        ".claude-plugin/marketplace.json",
        "docs/installation.md",
    ]
    .into_iter()
    .chain(repository.files_in("docs/release-notes/", ".md"));
    for path in documents {
        let text = repository.text(path).unwrap_or_default();
        for (index, line) in text.lines().enumerate() {
            let wrong = ADDRESS_PREFIXES.iter().any(|prefix| {
                line.split(prefix).skip(1).any(|rest| {
                    let mut parts = rest.split(['/', '"', ' ', ')', '#', '>']);
                    let owner = parts.next().unwrap_or_default();
                    let name = parts.next().unwrap_or_default();
                    name.trim_end_matches(['.', ',']).trim_end_matches(".git") == "argani"
                        && owner != REPOSITORY_OWNER
                })
            });
            if wrong {
                let number = index + 1;
                report.add_at(path, number, format!("structure: '{path}:{number}' names another address for this repository; use https://github.com/{REPOSITORY_OWNER}/argani"));
            }
        }
    }
    let marketplace = repository
        .text(".claude-plugin/marketplace.json")
        .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok());
    if let Some(marketplace) = marketplace
        && marketplace["owner"]["name"] != REPOSITORY_OWNER
    {
        report.add(".claude-plugin/marketplace.json", format!("structure: '.claude-plugin/marketplace.json' has another owner than the repository address; set owner.name to '{REPOSITORY_OWNER}'"));
    }
}

#[cfg(test)]
mod tests;
