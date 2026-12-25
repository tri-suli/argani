//! The base commit, and the commits after it.

use crate::structure::repository::Repository;

use super::Ci;

/// Output of a git command without its trailing line break.
fn git(repository: &Repository, arguments: &[&str]) -> Result<String, String> {
    let mut all = vec!["--no-replace-objects"];
    all.extend(arguments);
    repository
        .git(&all)
        .map(|output| output.trim_end().to_owned())
        .ok_or_else(|| {
            format!(
                "traceability: 'git {}' failed; run it in the repository and fix the error it prints",
                arguments.join(" ")
            )
        })
}

fn commit_of(repository: &Repository, name: &str) -> Option<String> {
    let commit = format!("{name}^{{commit}}");
    git(
        repository,
        &[
            "rev-parse",
            "--verify",
            "--quiet",
            "--end-of-options",
            &commit,
        ],
    )
    .ok()
}

fn first_commit(repository: &Repository) -> Result<String, String> {
    let roots = git(repository, &["rev-list", "--max-parents=0", "HEAD"])?;
    let oldest = roots.lines().last().unwrap_or_default();
    Ok(oldest.to_owned())
}

/// The base of a branch without an earlier state: where it left its source branch.
fn fork_point(repository: &Repository, branch: &str) -> Result<String, String> {
    let source = if branch.starts_with("hotfix/") {
        "main"
    } else {
        "develop"
    };
    let remote = format!("refs/remotes/origin/{source}");
    if branch.is_empty() || branch == "main" || branch == source {
        return first_commit(repository);
    }
    match commit_of(repository, &remote) {
        Some(tip) => git(repository, &["merge-base", &tip, "HEAD"]),
        None => first_commit(repository),
    }
}

fn is_final_release(tag: &str) -> Option<Vec<u64>> {
    let numbers: Vec<u64> = tag
        .strip_prefix('v')?
        .split('.')
        .map(|part| part.parse().ok())
        .collect::<Option<_>>()?;
    (numbers.len() == 3).then_some(numbers)
}

/// The commit after which the changes are new: `ci` describes the event of the CI run.
pub fn base(repository: &Repository, ci: Option<&Ci>) -> Result<String, String> {
    let missing = |name: &str| {
        format!("traceability: cannot find the base commit '{name}'; fetch the full history")
    };
    if git(repository, &["rev-parse", "--is-shallow-repository"])? == "true" {
        return Err("traceability: the clone is shallow, so the base commit cannot be found; fetch the full history, for example with 'fetch-depth: 0' on actions/checkout".into());
    }
    match ci {
        Some(ci) if ci.event.starts_with("pull_request") => {
            let target = format!("refs/remotes/origin/{}", ci.base_ref);
            let tip = commit_of(repository, &target).ok_or_else(|| missing(&target))?;
            git(repository, &["merge-base", &tip, "HEAD"])
        }
        Some(ci) if ci.event == "push" && ci.ref_type == "tag" => {
            let tags = git(
                repository,
                &[
                    "for-each-ref",
                    "--merged",
                    "HEAD",
                    "--format=%(refname:lstrip=2)",
                    "refs/tags/v*",
                ],
            )?;
            let here = git(repository, &["tag", "--no-column", "--points-at", "HEAD"])?;
            let last = tags
                .lines()
                .filter(|tag| !here.lines().any(|other| other == *tag))
                .filter_map(|tag| Some((is_final_release(tag)?, tag)))
                .max();
            match last {
                Some((_, tag)) => commit_of(repository, tag).ok_or_else(|| missing(tag)),
                None => first_commit(repository),
            }
        }
        Some(ci) if ci.event == "push" => {
            if ci.before.is_empty() {
                Err(missing("before"))
            } else if ci.before.bytes().all(|b| b == b'0') {
                fork_point(repository, &ci.ref_name)
            } else {
                // A forced push removes the earlier commit from the clone.
                match commit_of(repository, &ci.before) {
                    Some(before) => Ok(before),
                    None => fork_point(repository, &ci.ref_name),
                }
            }
        }
        _ => {
            // A detached checkout has no branch.
            let branch = git(repository, &["symbolic-ref", "--short", "--quiet", "HEAD"])
                .unwrap_or_default();
            match commit_of(repository, &format!("refs/remotes/origin/{branch}")) {
                Some(tip) => Ok(tip),
                None => fork_point(repository, &branch),
            }
        }
    }
}

/// Content of a file at a commit; `None` when the commit does not have it.
pub fn file_at(
    repository: &Repository,
    commit: &str,
    path: &str,
) -> Result<Option<String>, String> {
    if git(repository, &["ls-tree", "--name-only", commit, "--", path])?.is_empty() {
        return Ok(None);
    }
    git(
        repository,
        &["cat-file", "blob", &format!("{commit}:{path}")],
    )
    .map(Some)
}

/// A commit of type `fix`, with the issues it repairs or the reason why it needs no test.
pub struct Fix {
    pub commit: String,
    pub subject: String,
    pub issues: Vec<u32>,
    pub exempt: Option<String>,
}

fn is_fix(subject: &str) -> bool {
    let Some((kind, _)) = subject.split_once(": ") else {
        return false;
    };
    let kind = kind.strip_suffix('!').unwrap_or(kind);
    kind == "fix" || kind.starts_with("fix(") && kind.ends_with(')')
}

/// `#<number>` references; a reference into another repository (`owner/name#1`) does not count.
fn issues(text: &str) -> Vec<u32> {
    let mut found = Vec::new();
    for (index, _) in text.match_indices('#') {
        if text[..index].ends_with(char::is_alphanumeric) {
            continue;
        }
        let digits: String = text[index + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        // `#123abc` is a colour or a hash, not an issue.
        let word_goes_on = text[index + 1 + digits.len()..].starts_with(char::is_alphanumeric);
        if !word_goes_on
            && let Ok(number) = digits.parse()
            && !found.contains(&number)
        {
            found.push(number);
        }
    }
    found
}

const REFERENCE: &str = "Fix-reference:";
const EXEMPT: &str = "Fix-exempt:";

/// A dash or a dot explains nothing.
fn is_reason(text: &str) -> bool {
    text.chars().any(char::is_alphabetic)
}

/// The `<sha> <rest>` of a trailer that points to another commit.
fn pointer(value: &str) -> Option<(&str, &str)> {
    let (sha, rest) = value.trim().split_once(' ')?;
    (sha.len() >= 7 && sha.bytes().all(|b| b.is_ascii_hexdigit())).then(|| (sha, rest.trim()))
}

/// A `Fix-reference` trailer that names a commit outside of the `fix` commits of the range.
pub struct Reference {
    /// The commit that carries the trailer.
    pub commit: String,
    /// The named commit and its issues; `None` when the trailer cannot be read.
    pub target: Option<(String, Vec<u32>)>,
    /// Whether the named commit exists.
    pub known: bool,
}

/// The `fix` commits after `base`, with the follow-up trailers of the same range applied, and the
/// references that no such commit takes.
pub fn fixes(repository: &Repository, base: &str) -> Result<(Vec<Fix>, Vec<Reference>), String> {
    let range = format!("{base}..HEAD");
    let log = git(
        repository,
        &[
            "log",
            "-z",
            "--no-color",
            "--no-decorate",
            "--no-show-signature",
            "--encoding=UTF-8",
            "--format=%H%n%s%n%b",
            &range,
        ],
    )?;
    let mut found = Vec::new();
    let mut references: Vec<(String, Vec<u32>)> = Vec::new();
    let mut trailers = Vec::new();
    let mut exemptions = Vec::new();
    for entry in log.split('\0').filter(|entry| !entry.is_empty()) {
        let mut parts = entry.splitn(3, '\n');
        let commit = parts.next().unwrap_or_default();
        let subject = parts.next().unwrap_or_default();
        let body = parts.next().unwrap_or_default();
        let mut own = String::new();
        let mut exempt = None;
        for line in body.lines() {
            if let Some(value) = line.strip_prefix(REFERENCE) {
                let target = pointer(value)
                    .map(|(sha, rest)| (sha.to_owned(), issues(rest)))
                    .filter(|(_, numbers)| !numbers.is_empty());
                references.extend(target.clone());
                trailers.push((commit.to_owned(), target));
            } else if let Some(value) = line.strip_prefix(EXEMPT) {
                match pointer(value) {
                    Some((sha, reason)) => exemptions.push((sha.to_owned(), reason.to_owned())),
                    None => exempt = Some(value.trim().to_owned()).filter(|v| is_reason(v)),
                }
            } else {
                own.push_str(line);
                own.push('\n');
            }
        }
        if is_fix(subject) {
            found.push(Fix {
                commit: commit.to_owned(),
                subject: subject.to_owned(),
                issues: issues(&own),
                exempt,
            });
        }
    }
    for fix in &mut found {
        let referred: Vec<u32> = references
            .iter()
            .filter(|(sha, _)| fix.commit.starts_with(sha.as_str()))
            .flat_map(|(_, numbers)| numbers.clone())
            .collect();
        if !referred.is_empty() {
            fix.issues = referred;
        }
        if let Some((_, reason)) = exemptions
            .iter()
            .find(|(sha, reason)| fix.commit.starts_with(sha.as_str()) && is_reason(reason))
        {
            fix.exempt = Some(reason.clone());
        }
    }
    let outside = trailers
        .into_iter()
        .filter(|(_, target)| {
            target.as_ref().is_none_or(|(sha, _)| {
                !found.iter().any(|fix| fix.commit.starts_with(sha.as_str()))
            })
        })
        .map(|(commit, target)| Reference {
            commit,
            known: target
                .as_ref()
                .is_some_and(|(sha, _)| commit_of(repository, sha).is_some()),
            target,
        })
        .collect();
    Ok((found, outside))
}
