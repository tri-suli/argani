//! The source version and the CHANGELOG, judged against the release tags.

use super::repository::{Report, Repository};

const MANIFEST: &str = "src/Cargo.toml";
const VERSION_FILES: [&str; 2] = [MANIFEST, "src/Cargo.lock"];
const FIRST_RELEASE: Version = Version {
    numbers: [1, 0, 0],
    development: false,
};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Version {
    numbers: [u64; 3],
    development: bool,
}

/// Accepts `X.Y.Z` and `X.Y.Z-dev`, the only forms a source version may have.
fn parse(text: &str) -> Option<Version> {
    let (core, development) = match text.strip_suffix("-dev") {
        Some(core) => (core, true),
        None => (text, false),
    };
    let numbers: Vec<u64> = core
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    Some(Version {
        numbers: numbers.try_into().ok()?,
        development,
    })
}

pub fn source_version(repository: &Repository) -> Option<String> {
    let manifest: toml::Table = toml::from_str(&repository.text(MANIFEST)?).ok()?;
    // `version.workspace = true` is a table, which falls back to the shared value.
    let own = manifest
        .get("package")
        .and_then(|package| package.get("version")?.as_str());
    own.or_else(|| {
        manifest
            .get("workspace")?
            .get("package")?
            .get("version")?
            .as_str()
    })
    .map(str::to_owned)
}

pub fn check(repository: &Repository, report: &mut Report) {
    let changelog = repository.text("CHANGELOG.md").unwrap_or_default();
    if repository.has("CHANGELOG.md") && !changelog.lines().any(|line| line == "## [Unreleased]") {
        report.add(
            "CHANGELOG.md",
            "structure: 'CHANGELOG.md' has no '## [Unreleased]' section; add the heading".into(),
        );
    }
    let Some(text) = source_version(repository) else {
        report.add(
            MANIFEST,
            format!("structure: '{MANIFEST}' has no source version; set workspace.package.version"),
        );
        return;
    };
    let shallow = repository.git(&["rev-parse", "--is-shallow-repository"]);
    if shallow.is_some_and(|answer| answer.trim() == "true") {
        report.add(
            MANIFEST,
            "structure: the clone is shallow, so release tags cannot be read; fetch the full history, for example with 'fetch-depth: 0' on actions/checkout".into(),
        );
        return;
    }
    // Only tags in the history of the checkout count; tags of another history may exist in a clone.
    // A repository without a commit has no history, so no tags either.
    let tags = if repository
        .git(&["rev-parse", "--verify", "--quiet", "HEAD"])
        .is_none()
    {
        Some(String::new())
    } else {
        repository.git(&[
            "for-each-ref",
            "--merged",
            "HEAD",
            "--format=%(refname:lstrip=2)",
            "refs/tags/v*",
        ])
    };
    let Some(tags) = tags else {
        report.add(MANIFEST, "structure: the release tags cannot be read because git failed; run 'git for-each-ref --merged HEAD refs/tags' and fix the error it prints".into());
        return;
    };
    // Candidate tags carry a `-rc.<n>` suffix, which `parse` rejects.
    let last_release = tags
        .lines()
        .filter_map(|tag| {
            let version = parse(tag.strip_prefix('v')?)?;
            (!version.development).then_some((version, tag))
        })
        .max();
    let version = parse(&text);
    let valid = version.is_some_and(|version| match last_release {
        None => version.numbers == FIRST_RELEASE.numbers,
        Some((released, _)) => {
            let [major, minor, patch] = released.numbers;
            (version == released)
                || [
                    [major, minor, patch + 1],
                    [major, minor + 1, 0],
                    [major + 1, 0, 0],
                ]
                .contains(&version.numbers)
        }
    });
    if !valid {
        let expected = match last_release {
            None => "before the tag 'v1.0.0'; set it to 1.0.0-dev or 1.0.0".to_owned(),
            Some((_, tag)) => {
                format!("after the tag '{tag}'; set it to that release or to the next X.Y.Z")
            }
        };
        report.add(
            MANIFEST,
            format!("structure: '{MANIFEST}' has version '{text}', which is not valid {expected}"),
        );
    }
    if let (Some(version), Some((released, tag))) = (version, last_release) {
        let new_version = !version.development
            && version > released
            && changelog
                .lines()
                .any(|line| line.starts_with(&format!("## [{text}]")));
        if !new_version && !has_unreleased_entry(&changelog) {
            let Some(changed) = changed_product_files(repository, tag, &text) else {
                report.add(MANIFEST, format!("structure: cannot compare with '{tag}' because git failed; run 'git diff {tag}' and fix the error it prints"));
                return;
            };
            for path in changed {
                report.add(&path, format!("structure: '{path}' changed since '{tag}' without a CHANGELOG entry; describe the change under '## [Unreleased]' in CHANGELOG.md"));
            }
        }
    }
}

fn has_unreleased_entry(changelog: &str) -> bool {
    changelog
        .lines()
        .skip_while(|line| *line != "## [Unreleased]")
        .skip(1)
        .take_while(|line| !line.starts_with("## ["))
        .any(|line| line.starts_with("- "))
}

fn is_product_file(path: &str) -> bool {
    let in_crate = path.strip_prefix("src/crates/").is_some_and(|rest| {
        rest.split_once('/').is_some_and(|(_, inside)| {
            inside.starts_with("src/")
                || inside.starts_with("resources/")
                || inside == "Cargo.toml"
                || inside == "build.rs"
        })
    });
    let folders = ["src/app/", "src/resources/", "src/launcher/", "plugins/"];
    let files = ["src/build.rs", "src/package.json", "src/package-lock.json"];
    // The marketplace file changes after every release without an entry, so it is not listed.
    (folders.iter().any(|folder| path.starts_with(folder))
        && !path.starts_with("plugins/argani/evals/"))
        || files.contains(&path)
        || VERSION_FILES.contains(&path)
        || in_crate
}

/// `None` when git fails.
fn changed_product_files(repository: &Repository, tag: &str, version: &str) -> Option<Vec<String>> {
    let names = repository.git(&[
        "diff",
        "--no-ext-diff",
        "--name-only",
        "--no-renames",
        "-z",
        tag,
    ])?;
    let mut changed = Vec::new();
    for path in names.split('\0').filter(|path| is_product_file(path)) {
        if !VERSION_FILES.contains(&path) || !only_version_changed(repository, tag, path, version)?
        {
            changed.push(path.to_owned());
        }
    }
    Some(changed)
}

/// True when every changed line replaces the released version with the source version.
fn only_version_changed(
    repository: &Repository,
    tag: &str,
    path: &str,
    version: &str,
) -> Option<bool> {
    let line = |version: &str| format!("version = \"{version}\"");
    let old = line(tag.trim_start_matches('v'));
    let new = line(version);
    let difference = repository.git(&[
        "diff",
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--unified=0",
        tag,
        "--",
        path,
    ])?;
    Some(
        difference
            .lines()
            .skip_while(|line| !line.starts_with("@@"))
            .filter(|line| !line.starts_with("@@"))
            .all(|changed| changed == format!("-{old}") || changed == format!("+{new}")),
    )
}

#[cfg(test)]
mod tests;
