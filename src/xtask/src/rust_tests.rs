//! The `rust-tests` stage: tests with coverage, documentation tests, and the coverage threshold.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

use crate::process::Toolbox;

/// Line coverage that the whole workspace needs, in percent.
const MINIMUM_LINES: usize = 90;
/// The core modules, whose every line and region must run (NFR-QAS-002). The step action of the
/// factory and the fixed copy of the binary join them when they are built.
const CORE_FOLDER: &str = "/crates/argani-core/src/";
const CORE_MODULES: [&str; 11] = [
    // The checker of the artifacts, the stage, the board, and the guard of the hooks.
    "checker/",
    "stage/",
    "board/",
    "guard/",
    // The redaction, and the sync action with the way it reads and writes a task. Without the
    // extension, a file that gets a folder of parts stays in the list with them.
    "actions/redaction",
    "actions/waiting",
    "actions/spec_check",
    "actions/direction",
    "actions/entry",
    "actions/framework",
    "actions/journal",
];
/// Marks a line that does not count; a reason follows.
const EXCLUDED: &str = "// coverage: excluded - ";

#[derive(Default)]
struct Lines {
    counted: usize,
    covered: usize,
    excluded: usize,
    /// `<file>:<line>` of what never ran in the core modules.
    core_gaps: Vec<String>,
}

pub fn check(root: &Path, tools: &mut dyn Toolbox, say: &mut impl FnMut(String)) -> bool {
    let source = root.join("src");
    if !tools.run(&source, &["cargo", "llvm-cov", "--workspace", "--locked"])
        || !tools.run(
            &source,
            &["cargo", "test", "--workspace", "--doc", "--locked"],
        )
    {
        return false;
    }
    // Without `--workspace` the report covers the default members only.
    let command = ["cargo", "llvm-cov", "report", "--workspace", "--json"];
    let Some(report) = tools.capture(&source, &command) else {
        say("rust-tests: 'cargo llvm-cov report' failed; run it in src/ and fix the error it prints".into());
        return false;
    };
    let Some(lines) = count(&report, |path| std::fs::read_to_string(path).ok()) else {
        say("rust-tests: the coverage report has no measured line; run 'cargo llvm-cov report --workspace --json' in src/".into());
        return false;
    };
    let enforced = cfg!(all(target_os = "linux", target_arch = "x86_64"));
    // Tenths of a percent, rounded down, so that the shown value never overstates the coverage.
    let tenths = lines.covered * 1000 / lines.counted;
    say(format!(
        "rust-tests: line coverage is {}.{}% ({} of {} lines, {} excluded); the minimum is {MINIMUM_LINES}%{}",
        tenths / 10,
        tenths % 10,
        lines.covered,
        lines.counted,
        lines.excluded,
        if enforced {
            ""
        } else {
            ", enforced on Linux x86_64 only"
        }
    ));
    if enforced && tenths < MINIMUM_LINES * 10 {
        say("rust-tests: line coverage is below the minimum; add tests for the lines that 'cargo llvm-cov report --show-missing-lines' lists".into());
        return false;
    }
    for gap in &lines.core_gaps {
        say(format!(
            "rust-tests: the core module line '{gap}' has code that no test runs; add a test or mark the line with '{EXCLUDED}<reason>'"
        ));
    }
    !enforced || lines.core_gaps.is_empty()
}

/// Line, column, count, has a count, starts a region, is a gap: a segment of the JSON export.
type Segment = (u64, u64, u64, bool, bool, bool);

/// The counted, covered, and excluded lines of the JSON export; `None` when it measures no line.
fn count(report: &str, read: impl Fn(&str) -> Option<String>) -> Option<Lines> {
    let export: Value = serde_json::from_str(report).ok()?;
    let mut lines = Lines::default();
    let data = export["data"].as_array()?.iter();
    for file in data.flat_map(|data| data["files"].as_array().into_iter().flatten()) {
        let name = file["filename"].as_str()?;
        let core = name
            .split_once(CORE_FOLDER)
            .filter(|(_, path)| CORE_MODULES.iter().any(|module| path.starts_with(module)));
        let source = read(name).unwrap_or_default();
        let source: Vec<&str> = source.lines().collect();
        let segments: Vec<Segment> = serde_json::from_value(file["segments"].clone()).ok()?;
        let marked = |number: u64| {
            usize::try_from(number)
                .ok()
                .and_then(|number| source.get(number.checked_sub(1)?))
                .and_then(|text| text.split_once(EXCLUDED))
                .is_some_and(|(_, reason)| !reason.trim().is_empty())
        };
        let executed = executed_lines(&segments);
        if let Some((_, path)) = core {
            let regions = segments
                .iter()
                .filter(|&&(_, _, _, counted, starts, gap)| counted && starts && !gap)
                .map(|segment| (segment.0, segment.2));
            let missed: BTreeSet<u64> = regions
                .chain(executed.iter().copied())
                .filter(|(number, hits)| *hits == 0 && !marked(*number))
                .map(|(number, _)| number)
                .collect();
            let gaps = missed.iter().map(|number| format!("{path}:{number}"));
            lines.core_gaps.extend(gaps);
        }
        for (number, hits) in executed {
            if marked(number) {
                lines.excluded += 1;
            } else {
                lines.counted += 1;
                lines.covered += usize::from(hits > 0);
            }
        }
    }
    (lines.counted > 0).then_some(lines)
}

/// Each measured line with its execution count, derived as `LineCoverageStats` of LLVM does.
fn executed_lines(segments: &[Segment]) -> Vec<(u64, u64)> {
    let mut found = Vec::new();
    // The last segment before the line: its count still holds at the start of the line.
    let mut wrapped: Option<&Segment> = None;
    let mut rest = segments;
    let mut line = segments.first().map_or(0, |segment| segment.0);
    while !rest.is_empty() {
        let (here, later) = rest.split_at(rest.iter().take_while(|s| s.0 == line).count());
        let skipped = here
            .first()
            .is_some_and(|&(_, _, _, counted, starts, _)| !counted && starts);
        let regions = here
            .iter()
            .filter(|&&(_, _, _, counted, starts, gap)| counted && starts && !gap)
            .map(|segment| segment.2)
            .max();
        let before = wrapped.filter(|segment| segment.3).map(|segment| segment.2);
        if let Some(hits) = before.max(regions).filter(|_| !skipped) {
            found.push((line, hits));
        }
        wrapped = here.last().or(wrapped);
        rest = later;
        line += 1;
    }
    found
}

#[cfg(test)]
mod tests;
