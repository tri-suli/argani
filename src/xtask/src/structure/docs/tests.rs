use super::super::test_repository::{MANIFEST, TestRepository};

// req: FR-STR-010 AC 1
#[test]
fn reports_mermaid_blocks_and_missing_diagrams() {
    let repository = TestRepository::new();
    repository.write(
        "docs/factory.md",
        "```mermaid\ngraph TD\n```\n[flow](diagrams/flow.mmd)\n",
    );
    repository.reports("docs: 'docs/factory.md:1' embeds a Mermaid block");
    repository.reports("docs: 'docs/factory.md:4' links to a missing diagram 'diagrams/flow.mmd'");
    repository.write("docs/diagrams/flow.mmd", "graph TD\n");
    repository.omits("missing diagram");
}

// req: FR-STR-010 AC 2
#[test]
fn requires_the_references_once_the_version_is_not_a_prerelease() {
    let repository = TestRepository::new();
    repository.omits("missing the reference");
    repository.write("src/Cargo.toml", &MANIFEST.replace("1.0.0-dev", "1.0.0"));
    repository.reports("docs: README.md is missing the reference 'https://claude.com/resources/articles/the-ai-native-sdlc-playbook'");
}

// req: FR-STR-010 AC 3, FR-STR-010 AC 4, FR-STR-010 AC 5
#[test]
fn checks_the_contribution_and_instruction_files() {
    let repository = TestRepository::new();
    repository.write("CONTRIBUTING.md", "`cargo xtask build`\n");
    repository.write("AGENTS.md", "# Agents\n");
    repository.write("CLAUDE.md", "[Contributing](CONTRIBUTING.md)\n");
    repository.reports("docs: CONTRIBUTING.md is missing the command 'cargo xtask check'");
    repository.reports("docs: 'AGENTS.md' does not link to CONTRIBUTING.md");
    repository.reports("docs: CLAUDE.md does not import AGENTS.md");
}

// req: FR-STR-010 AC 7
#[test]
fn requires_a_link_to_the_installation_document() {
    let repository = TestRepository::new();
    repository.write("docs/installation.md", "# Installation\n");
    repository.reports("docs: README.md does not link to docs/installation.md");
    repository.write("README.md", "[Install](docs/installation.md)\n");
    repository.omits("installation.md");
}

// req: FR-REL-014 AC 1
#[test]
fn reports_another_repository_address() {
    let repository = TestRepository::new();
    repository.write("README.md", "https://github.com/tri-suli/argani\n");
    repository.omits("address");
    repository.write("README.md", "https://github.com/someone-else/argani.git\n");
    repository.write(
        ".claude-plugin/marketplace.json",
        "{\"owner\": {\"name\": \"someone\"}}\n",
    );
    repository.reports("structure: 'README.md:1' names another address");
    repository.reports("has another owner than the repository address");
}

// req: FR-STR-010 AC 1
#[test]
fn finds_mermaid_blocks_in_lists_and_quotes() {
    let repository = TestRepository::new();
    repository.write(
        "docs/a.md",
        "- ```mermaid\n> ```mermaid\n1. ~~~ mermaid\n> - ```mermaid\n",
    );
    for line in 1..=4 {
        repository.reports(&format!("docs: 'docs/a.md:{line}' embeds a Mermaid block"));
    }
}
