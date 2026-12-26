//! The decision table for `before-write` (PRD-06 section 10.4).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use super::claims::read_claim;
use super::path::{below, is_listed, resolve};
use super::{Actor, Caller, Decision, Denial, Rule, TaskPath};
use crate::checker::{Artifact, has_verdict, is_binary_written, status};
use crate::factory::ClaimFile;
use crate::home::{ArganiHome, HomeState, task_number};

/// What a write or edit tool is about to do to the file. A text is `None` when the hook reader
/// does not get it.
#[derive(Clone, Copy, Debug)]
pub enum Change<'a> {
    Write(Option<&'a str>),
    Edit {
        old: Option<&'a str>,
        new: Option<&'a str>,
        all: bool,
    },
}

/// Where a target path leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    Outside,
    /// In the Argani home; `path` is the real one.
    Home {
        path: PathBuf,
        task: Option<TaskPath>,
    },
    /// It could not be resolved, but it is written like a path of the home.
    Unresolved {
        path: PathBuf,
    },
}

/// Resolves `path` and tells whether it lies in the home. Reads no file of the home.
pub fn locate(home: &ArganiHome, cwd: &Path, path: &str) -> Target {
    let root = resolve(cwd, home.root()).unwrap_or_else(|_| home.root().to_owned());
    match resolve(cwd, Path::new(path)) {
        Ok(path) => match below(&root, &path) {
            // Another spelling of the home or of a name below it never leads to a permission.
            Some(inside) => Target::Home {
                task: task_path(&root, &inside).filter(|task| {
                    path.starts_with(&root)
                        && task.folder.ancestors().step_by(2).take(2).all(as_listed)
                }),
                path,
            },
            None => Target::Outside,
        },
        Err(_) => {
            let written = cwd.join(path);
            if below(&root, &written).is_some() || written.starts_with(home.root()) {
                Target::Unresolved { path: written }
            } else {
                Target::Outside
            }
        }
    }
}

/// Whether an existing folder is spelled as its parent lists it.
fn as_listed(folder: &Path) -> bool {
    !folder.exists()
        || folder
            .file_name()
            .and_then(|name| name.to_str())
            .zip(folder.parent())
            .is_some_and(|(name, parent)| is_listed(parent, name))
}

/// `inside` is the part below the home: `projects/<project>/tasks/<nn>-<slug>/<file>`.
fn task_path(root: &Path, inside: &Path) -> Option<TaskPath> {
    let parts: Vec<&str> = inside
        .iter()
        .map(|part| part.to_str())
        .collect::<Option<_>>()?;
    let ["projects", project, "tasks", name, rest @ ..] = parts.as_slice() else {
        return None;
    };
    let number = task_number(name)?;
    (!rest.is_empty() && !project.starts_with('.')).then(|| TaskPath {
        project: (*project).to_owned(),
        number,
        folder: root.join("projects").join(project).join("tasks").join(name),
        relative: rest.join("/"),
    })
}

/// `before-read` (section 10.4.2): `allow` for a file of a task folder, never a refusal.
pub fn judge_read(home: &ArganiHome, cwd: &Path, path: &str) -> Decision {
    argani_platform::panic_point("core");
    let usable = matches!(home.check(), Ok(HomeState::Current));
    match locate(home, cwd, path) {
        Target::Home { task: Some(_), .. } if usable => Decision::Allow,
        _ => Decision::None,
    }
}

/// What a failure while judging `target` means: a refusal inside a home, no opinion outside.
pub fn failed_write(home: &ArganiHome, target: &Target) -> Decision {
    let path = match target {
        Target::Outside => return Decision::None,
        _ if !home.root().exists() => return Decision::None,
        Target::Home { path, .. } | Target::Unresolved { path } => path,
    };
    Decision::deny(Rule::GuardError, path.display().to_string())
}

/// The decision for one write, and `guard-error` when it cannot be made inside the home.
pub fn judge_write(
    home: &ArganiHome,
    target: &Target,
    actor: &Actor<'_>,
    change: Change<'_>,
) -> Decision {
    argani_platform::panic_point("core");
    let (path, task) = match target {
        Target::Outside => return Decision::None,
        Target::Home { path, task } => (path.display().to_string(), task.as_ref()),
        Target::Unresolved { path } => (path.display().to_string(), None),
    };
    // A home that is not there yet has nothing to guard.
    if fs::metadata(home.root()).is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
        return Decision::None;
    }
    if !matches!(home.check(), Ok(HomeState::Current)) {
        return Decision::Deny(Denial {
            rule: Rule::BinaryOnly,
            path,
            logged: false,
        });
    }
    let rule = match task {
        _ if matches!(target, Target::Unresolved { .. }) => Rule::GuardError,
        None => Rule::BinaryOnly,
        Some(task) => match judge_task_write(home, Path::new(&path), task, actor, change) {
            Ok(None) => return Decision::Allow,
            Ok(Some(rule)) => rule,
            Err(_) => Rule::GuardError,
        },
    };
    Decision::deny(rule, path)
}

/// Rows 5 to 13; `None` is a lawful write.
fn judge_task_write(
    home: &ArganiHome,
    path: &Path,
    task: &TaskPath,
    actor: &Actor<'_>,
    change: Change<'_>,
) -> io::Result<Option<Rule>> {
    let first = task.relative.split('/').next();
    if first == Some("notes") {
        return Ok(Some(Rule::HumanNotes));
    }
    if is_binary_written(&task.relative) {
        return Ok(Some(Rule::BinaryOnly));
    }
    if task.folder.join("cancel.md").try_exists()? {
        return Ok(Some(Rule::TaskCancelled));
    }
    if actor.caller == Caller::Main {
        return Ok(Some(Rule::NoAgentRun));
    }
    if let Some(rule) = judge_run(home, path, task, actor)? {
        return Ok(Some(rule));
    }
    judge_content(path, &task.relative, change)
}

/// Rows 9 to 12: whether a running agent run of the claim may write `path`.
fn judge_run(
    home: &ArganiHome,
    path: &Path,
    task: &TaskPath,
    actor: &Actor<'_>,
) -> io::Result<Option<Rule>> {
    let claim = match read_claim(home, &task.project, task.number)? {
        ClaimFile::Present(claim) => claim,
        ClaimFile::Newer(_) => return Ok(Some(Rule::ClaimSchemaNewer)),
        ClaimFile::Absent | ClaimFile::Damaged => return Ok(Some(Rule::ClaimNotHeld)),
    };
    if let (Some(caller), Some(holder)) = (actor.session, claim.agent_session.as_deref())
        && caller != holder
    {
        return Ok(Some(Rule::ClaimNotHeld));
    }
    // A reader that cannot tell agents apart takes the runs of every agent together.
    let mut runs = claim
        .running_agents
        .iter()
        .filter(|running| match actor.caller {
            Caller::Subagent(name) => running.run.step.agent == name,
            Caller::Main | Caller::Unknown => true,
        })
        .peekable();
    if runs.peek().is_none() {
        return Ok(Some(Rule::AgentNotRunning));
    }
    let mut outputs: Vec<String> = Vec::new();
    for output in runs.flat_map(|running| &running.write) {
        if resolve(&task.folder, Path::new(output)).is_ok_and(|real| real == path) {
            return Ok(None);
        }
        if !outputs.contains(output) {
            outputs.push(output.clone());
        }
    }
    Ok(Some(Rule::NotYourOutput(outputs)))
}

/// The text of the file as it is now; `None` when there is no file.
fn current(path: &Path) -> io::Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(content) => Ok(Some(content)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// The content after the tool has run, `Ok(None)` when it cannot be told.
fn after(before: Option<&[u8]>, old: &str, new: &str, all: bool) -> Option<String> {
    let before = before.map(std::str::from_utf8).transpose().ok()?;
    match before {
        None | Some("") => old.is_empty().then(|| new.to_owned()),
        Some(text) if old.is_empty() || !text.contains(old) => None,
        Some(text) if all => Some(text.replace(old, new)),
        Some(text) => Some(text.replacen(old, new, 1)),
    }
}

/// Row 13 (FR-HOK-006).
fn judge_content(path: &Path, relative: &str, change: Change<'_>) -> io::Result<Option<Rule>> {
    let words: &[&str] = match Artifact::from_path(relative) {
        Some(Artifact::Review { .. }) => &["PASS", "CHANGES"],
        Some(Artifact::Decision) => &["APPROVE", "ESCALATE"],
        Some(Artifact::Intent | Artifact::Spec) => &[],
        _ => return Ok(None),
    };
    let content = match change {
        Change::Write(Some(content)) => content.to_owned(),
        Change::Edit {
            old: Some(old),
            new: Some(new),
            all,
        } => match after(current(path)?.as_deref(), old, new, all) {
            Some(content) => content,
            None => return Ok(Some(Rule::ContentUnknown)),
        },
        // What cannot be checked is not allowed.
        _ => return Ok(Some(Rule::ContentUnknown)),
    };
    if !words.is_empty() {
        return Ok((!has_verdict(&content, words)).then_some(Rule::VerdictLine));
    }
    let before = current(path)?.and_then(|text| status(&String::from_utf8_lossy(&text)));
    let after = status(&content);
    Ok((after != before && after.as_deref() != Some("draft")).then_some(Rule::StatusChanged))
}
