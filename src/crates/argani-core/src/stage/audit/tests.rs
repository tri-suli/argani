use super::audit;
use crate::home::TaskSnapshot;
use crate::stage::tests::{Folder, decision, handover, project_with, returned, review};

fn done() -> Folder {
    Folder::clean()
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1))
}

/// The keys and files of what the audit reports.
fn found(folder: Folder) -> Vec<(&'static str, String)> {
    let violations = audit(&folder.0, &project_with("")).expect("a Done task");
    violations
        .into_iter()
        .map(|violation| (violation.key.name(), violation.file))
        .collect()
}

fn expected(key: &'static str, file: &str) -> Vec<(&'static str, String)> {
    vec![(key, file.to_owned())]
}

const ACCEPTANCE: &str = "review/round-1/acceptance.md";

// req: FR-ART-025 AC 1
#[test]
fn reports_a_criterion_without_an_entry() {
    let whole = String::from_utf8(done().0.files[ACCEPTANCE].clone().unwrap()).unwrap();
    let first = whole.split("## AC-2").next().unwrap();
    let cut = format!("{first}## Request deviations\nNone\n\n=== END OF ACCEPTANCE ===\n");
    let found = found(done().with(ACCEPTANCE, cut));
    assert!(
        found.contains(&("acceptance-entry-missing", ACCEPTANCE.to_owned())),
        "{found:?}"
    );
}

// req: FR-ART-025 AC 2
#[test]
fn reports_a_merge_request_file() {
    assert_eq!(
        found(done().with("mr.md", "x\n")),
        expected("unknown-file", "mr.md")
    );
}

// req: FR-ART-025 AC 3
#[test]
fn leaves_the_notes_folder_and_reports_a_note_beside_the_artifacts() {
    assert_eq!(found(done()), []);
    let notes = done()
        .with("notes/catatan.md", "x\n")
        .with("notes/gambar/sketsa.png", "x");
    assert_eq!(found(notes), []);
    assert_eq!(
        found(done().with("catatan.md", "x\n")),
        expected("unknown-file", "catatan.md")
    );
}

// req: FR-ART-025 AC 4
#[test]
fn leaves_a_temporary_file_that_a_stop_left() {
    assert_eq!(found(done().with(".tmp-1-ab", "half")), []);
}

#[test]
fn reports_what_is_not_approved_or_did_not_pass() {
    let draft = String::from_utf8(done().0.files["intent.md"].clone().unwrap())
        .unwrap()
        .replace("approved by argani on 2026-12-04", "draft");
    assert_eq!(
        found(done().with("intent.md", draft)),
        expected("status-invalid", "intent.md")
    );
    assert_eq!(
        found(done().without("plan.md")),
        expected("file-missing", "plan.md")
    );
    assert_eq!(
        found(done().without("review/round-1/change.diff")),
        expected("file-missing", "review/round-1/change.diff")
    );
    let found_without_list = found(done().without("review/round-1/checklists.md"));
    assert_eq!(
        found_without_list,
        expected("file-missing", "review/round-1/checklists.md")
    );
    assert_eq!(
        found(done().with("review/round-1/review-code.md", review("CHANGES"))),
        expected("verdict-invalid", "review/round-1/review-code.md")
    );
    let failed = Folder::built(&[])
        .reviewed(1, "PASS", "FAIL")
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1));
    assert_eq!(
        found(failed),
        expected("acceptance-result-invalid", ACCEPTANCE)
    );
}

#[test]
fn skips_a_task_that_is_not_done_or_is_cancelled() {
    let project = project_with("");
    for folder in [Folder::clean(), done().with("cancel.md", "x\n")] {
        assert_eq!(audit(&folder.0, &project), None);
    }
}

// req: FR-ART-025 AC 4
#[test]
fn reports_hidden_files_and_links_on_disk_but_not_a_temporary_one() {
    let folder = tempfile::tempdir().unwrap();
    let done = done();
    for (name, content) in &done.0.files {
        let path = folder.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content.as_deref().unwrap()).unwrap();
    }
    std::fs::write(folder.path().join(".tmp-1-ab"), "half").unwrap();
    std::fs::write(folder.path().join(".hidden"), "x").unwrap();
    std::fs::create_dir(folder.path().join(".cache")).unwrap();
    std::os::unix::fs::symlink("intent.md", folder.path().join("linked.md")).unwrap();
    let snapshot = TaskSnapshot::read(folder.path()).unwrap();
    let found = audit(&snapshot, &project_with("")).unwrap();
    let files: Vec<&str> = found.iter().map(|found| found.file.as_str()).collect();
    assert_eq!(files, [".cache", ".hidden", "linked.md"]);
}

/// The audit of the files of `folder` as they are read back from a disk.
fn found_on_disk(folder: &Folder, more: &[(&str, &str)]) -> Vec<String> {
    let disk = tempfile::tempdir().unwrap();
    let files = folder.0.files.iter();
    let files = files.map(|(name, content)| (name.as_str(), content.as_deref().unwrap()));
    let more = more
        .iter()
        .map(|(name, content)| (*name, content.as_bytes()));
    for (name, content) in files.chain(more) {
        let file = disk.path().join(name);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, content).unwrap();
    }
    let snapshot = TaskSnapshot::read(disk.path()).unwrap();
    let violations = audit(&snapshot, &project_with("")).expect("a Done task");
    violations.into_iter().map(|found| found.file).collect()
}

// req: FR-ART-002 AC 1, FR-ART-002 AC 4, FR-BRD-022 AC 1
#[test]
fn knows_the_records_of_a_done_task_and_its_temporary_files() {
    let steps = "# Handover: a\n\nRound: 1\nMethod: steps\nVia: argani\n\n## merge\nBy: argani\n\
                 Result: done\n\nCompleted: 2026-12-04T10:00:00Z\n";
    let records = [
        ("returns/intent-1.md", &*returned("intent", 1)),
        ("task.json", "{}"),
        ("history.jsonl", ""),
        ("ratings.jsonl", ""),
        (".tmp-1-ab", ""),
        ("review/round-1/.tmp-2-cd", ""),
    ];
    for handover_note in [done(), done().with("handover.md", steps)] {
        assert_eq!(found_on_disk(&handover_note, &records), [""; 0]);
        let claimed = [&records[..], &[("claim.json", "{}")]].concat();
        assert_eq!(found_on_disk(&handover_note, &claimed), ["claim.json"]);
    }
}
