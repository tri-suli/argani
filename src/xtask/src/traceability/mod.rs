//! Traceability of requirements to tests and release checklist items, the `traceability` stage and
//! `cargo xtask requirements-trace`. It collects all violations before reporting them.

mod data;
mod history;
mod markers;
#[cfg(test)]
mod tests;

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::process::Toolbox;
use crate::structure::reached::never_run;
use crate::structure::repository::{DATA_FOLDERS, Repository};
use crate::structure::tokens::Language;
use data::{Item, Requirements, Status};
use markers::{Marker, Suite};

const DATA: &str = "src/xtask/data/requirements.json";
const TEMPLATE: &str = ".github/ISSUE_TEMPLATE/release-checklist.md";
const REPORT: &str = "requirements-trace.md";

/// The event of a GitHub Actions run, which decides the base commit.
pub struct Ci {
    pub event: String,
    pub base_ref: String,
    pub ref_name: String,
    pub ref_type: String,
    /// Commit before a push; only zeros for a new branch.
    pub before: String,
}

impl Ci {
    /// The event described by the variables of GitHub Actions; `read` returns "" for an unset one.
    fn from_variables(read: &dyn Fn(&str) -> String) -> Option<Self> {
        if read("GITHUB_ACTIONS") != "true" {
            return None;
        }
        let payload = std::fs::read_to_string(read("GITHUB_EVENT_PATH")).unwrap_or_default();
        let payload: serde_json::Value = serde_json::from_str(&payload).unwrap_or_default();
        Some(Self {
            event: read("GITHUB_EVENT_NAME"),
            base_ref: read("GITHUB_BASE_REF"),
            ref_name: read("GITHUB_REF_NAME"),
            ref_type: read("GITHUB_REF_TYPE"),
            before: payload["before"].as_str().unwrap_or_default().to_owned(),
        })
    }
}

/// A variable of this process, or "" when it is not set.
pub fn environment(name: &str) -> String {
    std::env::var(name).unwrap_or_default()
}

/// Runs the trace for the event of this process and writes the report to the target directory.
pub fn stage(root: &Path, tools: &mut dyn Toolbox, say: &mut dyn FnMut(String)) -> bool {
    trace_into_target(root, &environment, tools, say)
}

/// `cargo xtask requirements-trace`: exit code 0 when it passes, 1 otherwise.
pub fn command(
    root: &Path,
    variables: &dyn Fn(&str) -> String,
    tools: &mut dyn Toolbox,
    out: &mut dyn std::io::Write,
) -> u8 {
    // A closed output pipe must not change the exit code, so write errors are ignored.
    let passed = trace_into_target(root, variables, tools, &mut |line| {
        let _ = writeln!(out, "{line}");
    });
    let _ = out.flush();
    u8::from(!passed)
}

fn trace_into_target(
    root: &Path,
    variables: &dyn Fn(&str) -> String,
    tools: &mut dyn Toolbox,
    say: &mut dyn FnMut(String),
) -> bool {
    let Some(directory) = target_directory(root, tools) else {
        say("traceability: cannot read the target directory; run 'cargo metadata' in src/ and fix the error it prints".into());
        return false;
    };
    run(
        root,
        Ci::from_variables(variables).as_ref(),
        &directory,
        say,
    )
}

fn target_directory(root: &Path, tools: &mut dyn Toolbox) -> Option<PathBuf> {
    let command = ["cargo", "metadata", "--no-deps", "--format-version", "1"];
    let output = tools.capture(&root.join("src"), &command)?;
    let metadata: serde_json::Value = serde_json::from_str(&output).ok()?;
    metadata["target_directory"].as_str().map(PathBuf::from)
}

/// One proof of a requirement: an enabled test, or a checklist item.
#[derive(Default)]
struct Evidence {
    tests: Vec<(String, Suite)>,
    checklist: Vec<usize>,
}

#[derive(Default)]
struct Trace {
    evidence: BTreeMap<String, Evidence>,
    /// Issue numbers of the `bug:` markers of enabled tests.
    defects: BTreeSet<u32>,
    violations: Vec<String>,
    notes: Vec<String>,
}

pub fn run(
    root: &Path,
    ci: Option<&Ci>,
    report_directory: &Path,
    say: &mut dyn FnMut(String),
) -> bool {
    let Some(repository) = Repository::open(root) else {
        say(
            "traceability: cannot list the tracked files; run it inside a clone of the repository"
                .into(),
        );
        return false;
    };
    let requirements = match repository.text(DATA).map(|text| data::parse(&text)) {
        Some(Ok(requirements)) => requirements,
        other => {
            let reason = other
                .and_then(Result::err)
                .unwrap_or("it is not tracked".into());
            say(format!(
                "traceability: '{DATA}' cannot be used: {reason}; follow the format of the requirement list"
            ));
            return false;
        }
    };
    let items: BTreeMap<&str, &Item> = requirements
        .items
        .iter()
        .map(|item| (item.id.as_str(), item))
        .collect();
    let mut trace = Trace::default();
    read_tests(&repository, &items, &mut trace);
    read_template(&repository, &items, &requirements, &mut trace);
    check_enforced(&requirements.items, &mut trace);
    if let Err(message) = check_history(&repository, ci, &items, &mut trace) {
        trace.violations.push(message);
    }

    let report = report_directory.join(REPORT);
    let written = std::fs::create_dir_all(report_directory)
        .and_then(|()| std::fs::write(&report, render(&requirements.items, &trace)));
    match written {
        Ok(()) => trace.notes.push(format!(
            "traceability: report written to {}",
            report.display()
        )),
        Err(error) => trace.violations.push(format!(
            "traceability: cannot write '{}': {error}; make the target directory writable",
            report.display()
        )),
    }
    let open: Vec<&str> = requirements
        .items
        .iter()
        .filter(|item| !item.enforced && item.status != Status::Dihapus)
        .map(|item| item.id.as_str())
        .collect();
    trace.notes.push(format!(
        "traceability: not yet enforced ({}): {}",
        open.len(),
        open.join(", ")
    ));
    let passed = trace.violations.is_empty();
    trace
        .violations
        .into_iter()
        .chain(trace.notes)
        .for_each(say);
    passed
}

/// Reports markers that name an identifier outside the list, or a removed one.
fn check_names(
    place: &str,
    marker: &Marker,
    items: &BTreeMap<&str, &Item>,
    violations: &mut Vec<String>,
) {
    let Marker::Requirements(entries) = marker else {
        return;
    };
    for (id, _) in entries {
        match items.get(id.as_str()) {
            None => violations.push(format!("traceability: '{place}' names the unknown requirement '{id}'; fix the identifier or add it to {DATA}")),
            Some(item) if item.status == Status::Dihapus => violations.push(format!("traceability: '{place}' names the removed requirement '{id}'; remove it from the marker")),
            Some(_) => {}
        }
    }
}

fn malformed(place: &str) -> String {
    format!(
        "traceability: '{place}' has a malformed marker; write 'req: <ID>[ AC <n>][, ...]' or 'bug: #<issue>'"
    )
}

/// The suite that the location of a test implies.
fn suites_of(path: &str) -> &'static [Suite] {
    if path.starts_with("src/tests/server/fuzz/fuzz_targets/") {
        &[Suite::Nightly]
    } else if path
        .strip_prefix("src/tests/server/feature/")
        .is_some_and(|rest| {
            rest.split(['/', '.'])
                .any(|part| part == "stage_model" || part == "stage_conformance")
        })
    {
        &[Suite::Pr, Suite::Nightly]
    } else {
        &[Suite::Pr]
    }
}

fn read_tests(repository: &Repository, items: &BTreeMap<&str, &Item>, trace: &mut Trace) {
    let never_run = never_run(repository);
    for path in &repository.files {
        if !path.starts_with("src/") || DATA_FOLDERS.iter().any(|f| path.starts_with(f)) {
            continue;
        }
        let language = if path.ends_with(".rs") {
            Language::Rust
        } else if path.starts_with("src/tests/web/") && path.ends_with(".ts") {
            Language::TypeScript
        } else {
            continue;
        };
        let Some(source) = repository.text(path) else {
            continue;
        };
        if let Some(reason) = never_run.get(path) {
            for name in markers::test_names(&source, language) {
                trace.violations.push(format!(
                    "traceability: the test '{name}' never runs: '{path}' {reason}"
                ));
            }
        }
        for found in markers::scan(&source, language) {
            let place = format!("{path}:{}", found.line);
            let Ok((marker, suite)) = found.parsed else {
                trace.violations.push(malformed(&place));
                continue;
            };
            check_names(&place, &marker, items, &mut trace.violations);
            if never_run.contains_key(path) {
                continue;
            }
            let Some(test) = found.test else {
                trace.notes.push(format!("traceability: '{place}' has a marker that is not directly above a test, so it proves nothing"));
                continue;
            };
            if test.disabled {
                continue;
            }
            match marker {
                Marker::Bug(issue) => {
                    trace.defects.insert(issue);
                }
                Marker::Requirements(entries) => {
                    let suites = suite.as_ref().map_or(suites_of(path), std::slice::from_ref);
                    let location = format!("{path}:{}", test.line);
                    for (id, _) in entries {
                        let tests = &mut trace.evidence.entry(id).or_default().tests;
                        for suite in suites {
                            let proof = (location.clone(), *suite);
                            if !tests.contains(&proof) {
                                tests.push(proof);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn read_template(
    repository: &Repository,
    items: &BTreeMap<&str, &Item>,
    requirements: &Requirements,
    trace: &mut Trace,
) {
    let template = repository.text(TEMPLATE).unwrap_or_default();
    let mut present = Vec::new();
    for (number, line) in item_rows(&template) {
        let place = format!("{TEMPLATE}:{number}");
        for (start, _) in line.match_indices("req:") {
            let end = line[start..]
                .find(['`', '|'])
                .map_or(line.len(), |end| start + end);
            let Some(Ok((marker, _))) = markers::parse(&line[start..end]) else {
                trace.violations.push(malformed(&place));
                continue;
            };
            check_names(&place, &marker, items, &mut trace.violations);
            if let Marker::Requirements(entries) = &marker {
                for (id, _) in entries {
                    trace
                        .evidence
                        .entry(id.clone())
                        .or_default()
                        .checklist
                        .push(number);
                }
            }
            present.push(marker);
        }
    }
    for wanted in &requirements.checklist {
        let Some(Ok((marker, _))) = markers::parse(wanted) else {
            continue;
        };
        // Each entry needs its own item, so equal markers are counted.
        match present.iter().position(|found| *found == marker) {
            Some(index) => {
                present.swap_remove(index);
            }
            None => trace.violations.push(format!("traceability: '{TEMPLATE}' is missing the marker '{wanted}'; add the checklist item with that marker")),
        }
    }
}

/// The numbered table rows of the template, without HTML comments, with their line numbers.
fn item_rows(template: &str) -> Vec<(usize, String)> {
    let mut commented = false;
    let mut rows = Vec::new();
    for (number, line) in template.lines().enumerate() {
        let mut visible = String::new();
        let mut rest = line;
        loop {
            let mark = if commented { "-->" } else { "<!--" };
            let Some((before, after)) = rest.split_once(mark) else {
                break;
            };
            if !commented {
                visible.push_str(before);
            }
            commented = !commented;
            rest = after;
        }
        if !commented {
            visible.push_str(rest);
        }
        let item = visible
            .trim_start()
            .strip_prefix('|')
            .and_then(|row| row.split('|').next())
            .is_some_and(|cell| cell.trim().parse::<u32>().is_ok());
        if item {
            rows.push((number + 1, visible));
        }
    }
    rows
}

fn check_enforced(items: &[Item], trace: &mut Trace) {
    for item in items {
        if !item.enforced || item.status == Status::Dihapus {
            continue;
        }
        let id = &item.id;
        let Some(evidence) = trace.evidence.get(id) else {
            trace.violations.push(format!("traceability: '{id}' is enforced but has no enabled test and no checklist item; add the marker 'req: {id}' above its test"));
            continue;
        };
        for wanted in item.verification.iter().map(|v| v.suite) {
            let has = |suite| evidence.tests.iter().any(|(_, s)| *s == suite);
            let met = match wanted {
                Suite::Pr | Suite::Nightly | Suite::Weekly => has(wanted),
                // The release suite runs the other suites too and its manual part is the checklist,
                // so the evidence found above is enough. Self-hosting is not automated.
                Suite::Release | Suite::BeforeFirstRelease => true,
            };
            if !met {
                trace.violations.push(format!("traceability: '{id}' is enforced but has no test in the '{wanted}' suite; add one there or mark it with 'suite: {wanted}'"));
            }
        }
    }
}

/// The checks that compare with the base commit: enforced flags, and `fix` commits.
fn check_history(
    repository: &Repository,
    ci: Option<&Ci>,
    items: &BTreeMap<&str, &Item>,
    trace: &mut Trace,
) -> Result<(), String> {
    let base = history::base(repository, ci)?;
    if let Some(text) = history::file_at(repository, &base, DATA)? {
        match data::enforced_identifiers(&text) {
            Some(before) => {
                for id in before {
                    if !items.get(id.as_str()).is_some_and(|now| now.enforced) {
                        trace.violations.push(format!("traceability: '{id}' was enforced at the base commit and no longer is; set \"enforced\": true again"));
                    }
                }
            }
            None => trace.notes.push(format!("traceability: '{DATA}' at the base commit cannot be read, so enforced flags that were turned off are not detected")),
        }
    }
    let (fixes, references) = history::fixes(repository, &base)?;
    for reference in references {
        let commit = reference.commit.get(..12).unwrap_or(&reference.commit);
        match reference.target {
            None => trace.violations.push(format!("traceability: commit {commit} has a malformed 'Fix-reference' trailer; write 'Fix-reference: <sha> #<issue>'")),
            Some((sha, _)) if !reference.known => trace.violations.push(format!("traceability: commit {commit} refers to the unknown commit '{sha}'; use the hash of the commit it follows up")),
            Some((_, issues)) => {
                for issue in issues.iter().filter(|issue| !trace.defects.contains(issue)) {
                    trace.violations.push(format!("traceability: commit {commit}: issue #{issue} has no enabled test marked 'bug: #{issue}'; add the marker above the regression test"));
                }
            }
        }
    }
    for fix in fixes {
        let name = format!(
            "commit {} '{}'",
            fix.commit.get(..12).unwrap_or(&fix.commit),
            fix.subject
        );
        if let Some(reason) = &fix.exempt {
            trace
                .notes
                .push(format!("traceability: {name} is exempt: {reason}"));
        } else if fix.issues.is_empty() {
            trace.violations.push(format!("traceability: {name} names no issue; before the push add 'Fix-exempt: <reason>' to its body, afterwards add a commit with 'Fix-reference: <sha> #<issue>' or 'Fix-exempt: <sha> <reason>'"));
        } else {
            for issue in fix
                .issues
                .iter()
                .filter(|issue| !trace.defects.contains(issue))
            {
                trace.violations.push(format!("traceability: {name}: issue #{issue} has no enabled test marked 'bug: #{issue}'; add the marker above the regression test"));
            }
        }
    }
    Ok(())
}

fn render(items: &[Item], trace: &Trace) -> String {
    let mut report = String::from(
        "# Requirements trace\n\n| ID | Priority | Status | Enforced | Tests (suite) | Checklist lines |\n|----|----------|--------|----------|---------------|-----------------|\n",
    );
    for item in items {
        let evidence = trace.evidence.get(&item.id);
        let tests: Vec<String> = evidence
            .map(|e| {
                e.tests
                    .iter()
                    .map(|(at, suite)| format!("{at} ({suite})"))
                    .collect()
            })
            .unwrap_or_default();
        let checklist: Vec<String> = evidence
            .map(|e| e.checklist.iter().map(usize::to_string).collect())
            .unwrap_or_default();
        let tests = if tests.is_empty() {
            "**no test**".to_owned()
        } else {
            tests.join("<br>")
        };
        let priority = item
            .priority
            .as_ref()
            .map_or_else(|| "metric".to_owned(), |p| format!("{p:?}"));
        let enforced = if item.enforced { "yes" } else { "no" };
        let _ = writeln!(
            report,
            "| {} | {priority} | {:?} | {enforced} | {tests} | {} |",
            item.id,
            item.status,
            checklist.join(", ")
        );
    }
    report
}
