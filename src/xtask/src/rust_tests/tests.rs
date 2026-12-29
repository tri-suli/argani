use tempfile::TempDir;

use super::*;
use crate::check::tests::Recorder;

const REPORT: &str = "cargo llvm-cov report --workspace --json";

/// A JSON export with one file that has these segments.
fn export(segments: &str) -> String {
    format!(r#"{{"data": [{{"files": [{{"filename": "a.rs", "segments": [{segments}]}}]}}]}}"#)
}

/// One region per line, of which the first `covered` were executed.
fn regions(covered: usize, total: usize) -> String {
    let segments: Vec<String> = (1..=total)
        .map(|line| {
            let hits = usize::from(line <= covered);
            format!("[{line}, 1, {hits}, true, true, false], [{line}, 9, 0, false, false, false]")
        })
        .collect();
    export(&segments.join(", "))
}

fn run(report: &str) -> (bool, Vec<String>, Recorder) {
    let root = TempDir::new().unwrap();
    let mut tools = Recorder::default();
    tools.outputs.insert(REPORT.into(), report.into());
    let mut lines = Vec::new();
    let passed = check(root.path(), &mut tools, &mut |line| lines.push(line));
    (passed, lines, tools)
}

const ENFORCED: bool = cfg!(all(target_os = "linux", target_arch = "x86_64"));

// req: NFR-QAS-002
#[test]
fn needs_ninety_percent_of_the_lines_on_linux_x86_64() {
    let (passed, lines, tools) = run(&regions(900, 1000));
    assert!(passed, "{lines:?}");
    assert_eq!(
        tools.commands,
        [
            "cargo llvm-cov --workspace --locked",
            "cargo test --workspace --doc --locked",
        ]
    );

    let (passed, lines, _) = run(&regions(899, 1000));
    assert_eq!(passed, !ENFORCED, "{lines:?}");
    assert!(
        lines[0].contains("89.9% (899 of 1000 lines, 0 excluded)"),
        "{lines:?}"
    );
}

// req: NFR-QAS-002
#[test]
fn a_report_without_a_measured_line_fails() {
    for report in ["", "{}", r#"{"data": [{"files": []}]}"#, &export("")] {
        let (passed, lines, _) = run(report);
        assert!(!passed, "{report}: {lines:?}");
    }
}

/// The counted, covered, and excluded lines of one file.
fn counted(segments: &str, source: &str) -> (usize, usize, usize) {
    let lines = count(&export(segments), |_| Some(source.into())).unwrap();
    (lines.counted, lines.covered, lines.excluded)
}

// The segments are [line, column, count, has a count, starts a region, is a gap].
#[test]
fn reads_the_lines_from_the_segments_as_llvm_does() {
    // A function over lines 1 to 5 with a block that never ran from line 2 to line 4: the line that
    // enters the block counts as run, the two lines that start inside it do not.
    let nested = "[1, 1, 7, true, true, false], [2, 9, 0, true, true, false], \
                  [4, 2, 7, true, false, false], [5, 2, 0, false, false, false]";
    assert_eq!(counted(nested, ""), (5, 3, 0));
    // A gap does not make a line run, and nothing is measured where code was skipped.
    let gap = "[1, 1, 0, true, true, false], [1, 5, 3, true, true, true], \
               [2, 1, 0, false, true, false], [3, 1, 0, false, false, false]";
    assert_eq!(counted(gap, ""), (1, 0, 0));
}

// req: NFR-QAS-002
#[test]
fn leaves_marked_lines_out_and_counts_them() {
    let source =
        "a();\nb(); // coverage: excluded - unreachable on Linux\nc(); // coverage: excluded - \n";
    let segments = "[1, 1, 3, true, true, false], [2, 1, 0, true, true, false], \
                    [3, 1, 0, true, true, false], [3, 5, 0, false, false, false]";
    assert_eq!(counted(segments, source), (2, 1, 1));
}

// req: NFR-QAS-002
#[test]
fn needs_every_region_of_a_core_module_on_linux_x86_64() {
    // The line runs, but the second region in it does not.
    let segments = "[1, 1, 3, true, true, false], [1, 9, 0, true, true, false], \
                    [1, 12, 3, true, false, false], [2, 1, 0, false, false, false]";
    let report = |file: &str| {
        let path = format!("/clone/src/crates/argani-core/src/{file}");
        export(segments).replace("a.rs", &path)
    };
    for core in ["stage/mod.rs", "actions/entry.rs"] {
        let (passed, lines, _) = run(&report(core));
        assert_eq!(passed, !ENFORCED, "{lines:?}");
        let gap = format!("rust-tests: the core module line '{core}:1' has code that no test runs");
        assert!(lines[1].starts_with(&gap), "{lines:?}");
    }
    let (passed, lines, _) = run(&report("ledger/mod.rs"));
    assert!(passed && lines.len() == 1, "{lines:?}");

    let source = "a(b?); // coverage: excluded - the folder was just read\n";
    let marked = count(&report("stage/mod.rs"), |_| Some(source.into())).unwrap();
    assert!(marked.core_gaps.is_empty(), "{:?}", marked.core_gaps);

    // The mark leaves out its own line, not the rest of a region that never ran.
    let region = "[1, 1, 0, true, true, false], [2, 9, 0, false, false, false]";
    let path = "/clone/src/crates/argani-core/src/stage/mod.rs";
    let marked = count(&export(region).replace("a.rs", path), |_| {
        Some(source.into())
    });
    assert_eq!(marked.unwrap().core_gaps, ["stage/mod.rs:2"]);
}

// req: NFR-QAS-002
#[test]
fn every_core_module_is_in_the_source() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    for module in CORE_MODULES {
        let path = format!("{}{CORE_FOLDER}{module}", source.display());
        let found = if module.ends_with('/') {
            Path::new(&path).is_dir()
        } else {
            Path::new(&format!("{path}.rs")).is_file()
        };
        assert!(found, "{module} is not in {CORE_FOLDER}");
    }
}
