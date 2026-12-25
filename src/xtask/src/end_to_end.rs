//! The `end-to-end-tests` stage: the end-to-end target and Playwright, both on the release binaries.

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::process::Toolbox;
use crate::product::{Kind, Workspace, shown};

pub fn check(root: &Path, tools: &mut dyn Toolbox, say: &mut impl FnMut(String)) -> bool {
    let source = root.join("src");
    let Some(workspace) = Workspace::read(&source, tools) else {
        say(
            "end-to-end-tests: 'cargo metadata' failed; run it in src/ and fix the error it prints"
                .into(),
        );
        return false;
    };
    let binary = workspace.binary(Kind::Local);
    let distribution = workspace.binary(Kind::Distribution);
    let mut missing = Vec::new();
    // The stage never builds, so the path and age of each binary are shown to expose a stale one.
    for (path, label, command) in [
        (&binary, "release binary", "build"),
        (
            &distribution,
            "distribution release binary",
            "release-build",
        ),
    ] {
        let name = shown(root, path);
        match path.metadata().and_then(|metadata| metadata.modified()) {
            Ok(modified) => say(format!(
                "end-to-end-tests: {label} '{name}', modified {}",
                timestamp(modified)
            )),
            Err(_) => missing.push(format!(
                "check: {label} '{name}' not found; run 'cargo xtask {command}' first"
            )),
        }
    }
    // Last, so that nothing stands between them and the result of the stage.
    if !missing.is_empty() {
        missing.into_iter().for_each(say);
        return false;
    }
    let variables = [
        ("ARGANI_TEST_BINARY", binary.as_os_str()),
        ("ARGANI_TEST_RELEASE_BINARY", distribution.as_os_str()),
    ];
    let target = [
        "cargo",
        "test",
        "--package",
        "argani",
        "--test",
        "end_to_end",
        "--locked",
    ];
    tools.run_with(&source, &target, &variables)
        && tools.run_with(
            &source,
            &["npx", "--no-install", "playwright", "test"],
            &variables,
        )
}

/// `time` as `YYYY-MM-DD HH:MM:SS UTC`.
fn timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_secs());
    let (days, rest) = (seconds / 86_400, seconds % 86_400);
    // Civil date from a day number, with years that start in March.
    let day = days + 719_468;
    let era = day / 146_097;
    let day_of_era = day % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_from_march = (5 * day_of_year + 2) / 153;
    let date = day_of_year - (153 * month_from_march + 2) / 5 + 1;
    let month = (month_from_march + 2) % 12 + 1;
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{date:02} {:02}:{:02}:{:02} UTC",
        rest / 3600,
        rest / 60 % 60,
        rest % 60
    )
}

#[cfg(test)]
mod tests;
