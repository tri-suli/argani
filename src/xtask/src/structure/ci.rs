//! Workflow steps: only `cargo xtask` and the allowed steps, and no automatic retry of tests.

use std::collections::BTreeMap;

use serde::Deserialize;
use serde_saphyr::Spanned;

use super::repository::{Report, Repository};
use super::source::production_tokens;
use super::tokens::{Kind, Language, Token, closing, follows, lex};

const WORKFLOWS: &str = ".github/workflows/";
const PULL_REQUEST_WORKFLOW: &str = ".github/workflows/check.yml";
/// Steps that must run, in this order, before `cargo xtask check` in the pull request workflow.
const STEPS_BEFORE_CHECK: [&str; 2] = [
    "npm ci",
    "npx playwright install --with-deps --only-shell chromium",
];
const ALLOWLIST: &str = include_str!("../../data/ci-allowlist.toml");

#[derive(Deserialize)]
struct Workflow {
    jobs: BTreeMap<String, Job>,
}

#[derive(Deserialize)]
struct Job {
    uses: Option<Spanned<String>>,
    #[serde(rename = "if")]
    condition: Option<serde_json::Value>,
    #[serde(rename = "continue-on-error")]
    ignored_failure: Option<serde_json::Value>,
    #[serde(default)]
    steps: Vec<Step>,
}

#[derive(Deserialize)]
struct Step {
    uses: Option<Spanned<String>>,
    run: Option<Spanned<String>>,
    #[serde(rename = "working-directory")]
    working_directory: Option<String>,
    #[serde(rename = "if")]
    condition: Option<serde_json::Value>,
    #[serde(rename = "continue-on-error")]
    ignored_failure: Option<serde_json::Value>,
}

struct Allowlist {
    uses: Vec<String>,
    run: Vec<String>,
}

impl Allowlist {
    fn read(data: &str) -> Option<Self> {
        let table: toml::Table = toml::from_str(data).ok()?;
        let list = |key: &str| -> Option<Vec<String>> {
            table
                .get(key)?
                .as_array()?
                .iter()
                .map(|item| item.as_str().map(str::to_owned))
                .collect()
        };
        Some(Self {
            uses: list("uses")?,
            run: list("run")?,
        })
    }

    fn allows_action(&self, reference: &str) -> bool {
        let name = reference.split('@').next().unwrap_or(reference);
        self.uses.iter().any(|allowed| allowed == name)
    }

    /// Every command of a script must be allowed, so that nothing can be chained behind an allowed one.
    fn allows_script(&self, script: &str) -> bool {
        script
            .replace("\\\n", " ")
            .split(['\n', ';', '&', '|'])
            .map(str::trim)
            .filter(|command| !command.is_empty() && !command.starts_with('#'))
            .all(|command| {
                !command.contains("$(")
                    && !command.contains('`')
                    && (starts_with_command(command, "cargo xtask")
                        || self.run.iter().any(|allowed| {
                            // An entry ending in '@' must be followed by a version.
                            if allowed.ends_with('@') {
                                command.strip_prefix(allowed.as_str()).is_some_and(|rest| {
                                    rest.starts_with(|c: char| c.is_ascii_digit())
                                })
                            } else {
                                starts_with_command(command, allowed)
                            }
                        }))
            })
    }
}

fn starts_with_command(command: &str, prefix: &str) -> bool {
    command
        .strip_prefix(prefix)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(' '))
}

pub fn check(repository: &Repository, report: &mut Report) {
    let Some(allowlist) = Allowlist::read(ALLOWLIST) else {
        report.add("", "structure: 'src/xtask/data/ci-allowlist.toml' cannot be read; give it the 'uses' and 'run' lists".into());
        return;
    };
    for path in repository.files_in(WORKFLOWS, "") {
        let text = repository.text(path).unwrap_or_default();
        match serde_saphyr::from_str::<Workflow>(&text) {
            Ok(workflow) => {
                steps(path, &workflow, &allowlist, report);
                repeated_tests(path, &workflow, report);
                if path == PULL_REQUEST_WORKFLOW {
                    pull_request_steps(path, &workflow, report);
                }
            }
            Err(_) => report.add(
                path,
                format!("structure: '{path}' is not a readable workflow; fix its YAML"),
            ),
        }
        workflow_retries(path, &text, report);
    }
    for path in ["src/playwright.config.ts", "src/vite.config.ts"] {
        if let Some(text) = repository.text(path) {
            configured_retries(path, &lex(&text, Language::TypeScript), report);
        }
    }
    // In test files the options of a test, after its title, and `describe.configure(...)` can switch
    // retries on.
    for path in repository.files_in("src/tests/web/", ".ts") {
        let tokens = lex(
            &repository.text(path).unwrap_or_default(),
            Language::TypeScript,
        );
        for open in (0..tokens.len()).filter(|i| follows(&tokens, *i, &["configure", "("])) {
            configured_retries(path, &tokens[open + 1..=closing(&tokens, open + 1)], report);
        }
        for title in 1..tokens.len() {
            if tokens[title - 1].is("(")
                && tokens[title].kind == Kind::Text
                && follows(&tokens, title + 1, &[",", "{"])
            {
                let options = &tokens[title + 2..=closing(&tokens, title + 2)];
                configured_retries(path, options, report);
            }
        }
    }
    // The test commands that this tool starts.
    for path in repository.files_in("src/xtask/src/", ".rs") {
        if path.ends_with("/tests.rs") {
            continue;
        }
        for token in production_tokens(&repository.text(path).unwrap_or_default()) {
            let option = token.text.strip_prefix("--").unwrap_or_default();
            let name = option.split('=').next().unwrap_or_default();
            if token.kind == Kind::Text && ["retry", "retries"].contains(&name) {
                retry(path, token.line, report);
            }
        }
    }
}

fn steps(path: &str, workflow: &Workflow, allowlist: &Allowlist, report: &mut Report) {
    let mut reject = |line: u64| {
        let line = usize::try_from(line).unwrap_or_default();
        report.add_at(path, line, format!("structure: '{path}:{line}' runs a CI step that is not allowed; call 'cargo xtask' or add the step to src/xtask/data/ci-allowlist.toml"));
    };
    for job in workflow.jobs.values() {
        let actions = job
            .uses
            .iter()
            .chain(job.steps.iter().filter_map(|step| step.uses.as_ref()));
        for action in actions {
            if !allowlist.allows_action(&action.value) {
                reject(action.referenced.line());
            }
        }
        for script in job.steps.iter().filter_map(|step| step.run.as_ref()) {
            if !allowlist.allows_script(&script.value) {
                reject(script.referenced.line());
            }
        }
    }
}

fn pull_request_steps(path: &str, workflow: &Workflow, report: &mut Report) {
    let prepared = workflow.jobs.values().any(|job| {
        let mut wanted = STEPS_BEFORE_CHECK.iter().peekable();
        job.steps.iter().any(|step| {
            let command = step.run.as_ref().map_or("", |run| run.value.trim());
            let in_source = step.working_directory.as_deref() == Some("src");
            if in_source && wanted.peek().is_some_and(|next| command == **next) {
                wanted.next();
            }
            wanted.peek().is_none() && command == "cargo xtask check"
        })
    });
    if !prepared {
        report.add(path, format!(
            "structure: '{path}' does not run 'cargo xtask check' after its preparation; add the steps '{}' in src/ before it",
            STEPS_BEFORE_CHECK.join("' and '")
        ));
    }
}

fn retry(path: &str, line: usize, report: &mut Report) {
    report.add_at(path, line, format!("structure: '{path}:{line}' retries automatically; remove the retry and fix the unstable test"));
}

/// A check that runs again after a failure, or whose failure is ignored, hides an unstable test.
/// The benchmark is the one task that may be measured again, so it is not covered.
fn repeated_tests(path: &str, workflow: &Workflow, report: &mut Report) {
    let after_failure = |condition: &Option<serde_json::Value>| {
        condition
            .as_ref()
            .and_then(serde_json::Value::as_str)
            .is_some_and(|text| {
                let text: String = text.to_ascii_lowercase().split_whitespace().collect();
                // Without a status function a task runs only after a success.
                ["failure(", "always(", "cancelled(", "success("]
                    .iter()
                    .any(|function| text.contains(function))
            })
    };
    let ignores =
        |value: &Option<serde_json::Value>| value.as_ref().is_some_and(|value| *value != false);
    for job in workflow.jobs.values() {
        for step in &job.steps {
            let Some(script) = &step.run else { continue };
            let runs = |task: &str| {
                let mut commands = script.value.split(['\n', ';', '&', '|']).map(str::trim);
                commands.any(|command| starts_with_command(command, task))
            };
            let repeats = runs("cargo xtask check")
                && (after_failure(&job.condition) || after_failure(&step.condition));
            let hidden = runs("cargo xtask")
                && (ignores(&job.ignored_failure) || ignores(&step.ignored_failure));
            if repeats || hidden {
                let line = usize::try_from(script.referenced.line()).unwrap_or_default();
                retry(path, line, report);
            }
        }
    }
}

/// Failing tests are never retried until they pass.
fn workflow_retries(path: &str, text: &str, report: &mut Report) {
    for (index, line) in text.lines().enumerate() {
        let code = line.split('#').next().unwrap_or_default();
        let code = code.to_ascii_lowercase();
        if code.contains("retry") || code.contains("retries") {
            retry(path, index + 1, report);
        }
    }
}

/// Only `retries: 0` and `retry: 0` leave retries off.
fn configured_retries(path: &str, tokens: &[Token], report: &mut Report) {
    for (index, token) in tokens.iter().enumerate() {
        if token.text != "retries" && token.text != "retry" {
            continue;
        }
        let off = follows(tokens, index + 1, &[":", "0"])
            && tokens.get(index + 3).is_none_or(|t| t.is(",") || t.is("}"));
        if !off {
            retry(path, token.line, report);
        }
    }
}

#[cfg(test)]
mod tests;
