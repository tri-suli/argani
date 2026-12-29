use std::fs::{self, File};
use std::io;
use std::os::unix::ffi::OsStringExt;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use argani_platform::Operation;
use argani_platform::lock::{ActionLocks, Holder, Lock, LockGuard};
use argani_platform::test_interface::record;
use serde_json::Value;

use super::compare::{compare, load};
use super::create::{check_size, copy};
use super::patch::{self, Time, quoted};
use super::rules::{path_of, walk};
use super::*;

/// The name of the work folder of a reservation, of the form that the binary makes.
const WORK: &str = "0123456789abcdef";

/// A project and the folder of its snapshot, both temporary.
struct Fixture {
    folder: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let fixture = Self {
            folder: tempfile::tempdir().unwrap(),
        };
        fs::create_dir(fixture.project()).unwrap();
        fs::create_dir(fixture.copy()).unwrap();
        fixture
    }

    fn project(&self) -> PathBuf {
        self.folder.path().join("project")
    }

    fn copy(&self) -> PathBuf {
        self.folder.path().join(WORK)
    }

    /// A path outside the project.
    fn outside(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        let path = self.project().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    /// A file of NUL bytes that takes no space until it is copied.
    fn sparse(&self, name: &str, size: u64) {
        let path = self.project().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        File::create(path).unwrap().set_len(size).unwrap();
    }

    fn remove(&self, name: &str) {
        fs::remove_file(self.project().join(name)).unwrap();
    }

    fn link(&self, name: &str, target: impl AsRef<Path>) {
        let path = self.project().join(name);
        let _ = fs::remove_file(&path);
        symlink(target, path).unwrap();
    }

    fn mode(&self, name: &str, mode: u32) {
        let path = self.project().join(name);
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    }

    fn create_with(&self, ignore: &[&str]) -> Result<u64> {
        create(&self.project(), &owned(ignore), &self.copy(), &mut || false)
    }

    fn create(&self) -> u64 {
        self.create_with(&[]).unwrap()
    }

    fn diff_with(&self, ignore: &[&str]) -> Result<Vec<u8>> {
        diff(
            &self.copy(),
            &self.project(),
            &owned(ignore),
            // The tests of the limit give their own; the others may run on a busy machine.
            Duration::from_secs(3600),
        )
    }

    fn diff(&self) -> String {
        String::from_utf8_lossy(&self.diff_with(&[]).unwrap()).into_owned()
    }

    fn manifest(&self) -> Value {
        serde_json::from_slice(&fs::read(self.copy().join("manifest.json")).unwrap()).unwrap()
    }

    fn pipe(&self, name: &str) {
        let status = Command::new("mkfifo")
            .arg(self.project().join(name))
            .status()
            .unwrap();
        assert!(status.success());
    }

    /// The paths in the manifest, in its order.
    fn recorded(&self) -> Vec<String> {
        self.manifest()["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| entry["path"].as_str().unwrap_or("<hex>").to_owned())
            .collect()
    }

    fn entry(&self, path: &str) -> Value {
        self.manifest()["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["path"] == path)
            .cloned()
            .unwrap_or_default()
    }
}

fn owned(patterns: &[&str]) -> Vec<String> {
    patterns
        .iter()
        .map(|pattern| (*pattern).to_owned())
        .collect()
}

fn sha256(content: &[u8]) -> String {
    let mut content = content;
    let mut hashing = super::manifest::Hashing::new(&mut content);
    io::copy(&mut hashing, &mut io::sink()).unwrap();
    hashing.sha256()
}

/// The files a diff names, in its order.
fn changed(patch: &str) -> Vec<&str> {
    patch
        .lines()
        .filter_map(|line| line.strip_prefix("diff --git a/"))
        .filter_map(|line| line.split_once(" b/").map(|(path, _)| path))
        .collect()
}

/// The part of a diff that belongs to one path.
fn part<'a>(patch: &'a str, path: &str) -> &'a str {
    let head = format!("diff --git a/{path} b/{path}\n");
    let start = patch.find(&head).unwrap();
    let rest = &patch[start + head.len()..];
    let length = rest.find("diff --git ").unwrap_or(rest.len());
    &patch[start..start + head.len() + length]
}

fn files(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = vec![folder.to_owned()];
    while let Some(next) = folders.pop() {
        for entry in fs::read_dir(next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() && !path.is_symlink() {
                folders.push(path);
            } else {
                found.push(path.strip_prefix(folder).unwrap().display().to_string());
            }
        }
    }
    found.sort();
    found
}

// req: FR-TEC-006 AC 1, FR-TEC-006 AC 4
#[test]
fn a_change_of_one_file_is_the_whole_diff_and_the_project_stays_as_it_was() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "one\n");
    fixture.write("b.txt", "two\n");
    fixture.write("sub/c.txt", "three\n");
    fixture.write("node_modules/dep/index.js", "x\n");
    let before = files(&fixture.project());

    let size = fixture.create();
    assert_eq!(fixture.diff(), "");
    fixture.write("b.txt", "2\n");
    let patch = fixture.diff();

    assert_eq!(size, 14);
    assert_eq!(files(&fixture.project()), before);
    assert_eq!(
        files(&fixture.copy()),
        [
            "files/a.txt",
            "files/b.txt",
            "files/sub/c.txt",
            "manifest.json"
        ]
    );
    assert_eq!(
        patch,
        format!(
            "diff --git a/b.txt b/b.txt\nindex {}..{} 100644\n--- a/b.txt\n+++ b/b.txt\n\
             @@ -1 +1 @@\n-two\n+2\n",
            sha256(b"two\n"),
            sha256(b"2\n"),
        )
    );
}

// req: FR-TEC-006 AC 5
#[test]
fn only_the_ignore_files_of_the_project_itself_decide() {
    const INSIDE: &str = "ARGANI_CORE_TEST_USER_HOME";
    // The second run of this test has a home folder that ignores every log.
    if std::env::var_os(INSIDE).is_none() {
        let home = tempfile::tempdir().unwrap();
        fs::write(home.path().join("excludes"), "*.log\n").unwrap();
        let config = format!(
            "[core]\n\texcludesFile = {}\n",
            home.path().join("excludes").display()
        );
        fs::write(home.path().join(".gitconfig"), config).unwrap();
        let output = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "snapshot::tests::only_the_ignore_files_of_the_project_itself_decide",
            ])
            .env(INSIDE, "1")
            .env("HOME", home.path())
            .env_remove("XDG_CONFIG_HOME")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
        return;
    }
    let fixture = Fixture::new();
    fixture.write(".editorconfig", "x\n");
    fixture.write(".gitignore", "\u{feff}hidden.txt\n# comment\n[\n");
    fixture.write("sub/.gitignore", "inner.txt\n");
    fixture.write("hidden.txt", "x\n");
    fixture.write("sub/inner.txt", "x\n");
    fixture.write("keep.txt", "x\n");
    fixture.write("a.log", "x\n");
    fixture.write(".ignore", "keep.txt\n");
    fixture.write(".git/info/exclude", "keep.txt\n");
    fs::write(fixture.outside(".gitignore"), "*.txt\n").unwrap();

    fixture.create();

    assert_eq!(
        fixture.recorded(),
        [
            ".editorconfig",
            ".gitignore",
            ".ignore",
            "a.log",
            "keep.txt",
            "sub/.gitignore"
        ]
    );
}

// req: FR-TEC-006 AC 6
#[test]
fn recorded_files_stay_compared_whatever_is_ignored_later() {
    let fixture = Fixture::new();
    fixture.write(".gitignore", "old.txt\n");
    fixture.write("one.txt", "1\n");
    fixture.write("two.txt", "2\n");
    fixture.write("old.txt", "old\n");
    fixture.create();

    fixture.write(".gitignore", "one.txt\nnew-*\n");
    fixture.write("one.txt", "1 changed\n");
    fixture.write("two.txt", "2 changed\n");
    fixture.write("new-one.txt", "x\n");
    fixture.write("new-two.txt", "x\n");
    let patch = String::from_utf8(fixture.diff_with(&["two.txt", "new-two.txt"]).unwrap()).unwrap();

    assert_eq!(
        changed(&patch),
        [".gitignore", "old.txt", "one.txt", "two.txt"]
    );
    assert!(part(&patch, "one.txt").contains("-1\n+1 changed\n"));
    assert!(part(&patch, "two.txt").contains("-2\n+2 changed\n"));
    assert!(part(&patch, "old.txt").contains("new file mode 100644\n"));
}

// req: FR-TEC-006 AC 7
#[test]
fn a_change_of_the_execute_bit_alone_has_no_hunk() {
    let fixture = Fixture::new();
    fixture.write("migrations/run.sh", "go\n");
    fixture.create();

    fixture.mode("migrations/run.sh", 0o755);

    let hash = sha256(b"go\n");
    assert_eq!(
        fixture.diff(),
        format!(
            "diff --git a/migrations/run.sh b/migrations/run.sh\nold mode 100644\n\
             new mode 100755\nindex {hash}..{hash}\n"
        )
    );
}

// req: FR-TEC-006 AC 8
#[test]
fn links_are_recorded_as_their_target_and_never_followed() {
    let fixture = Fixture::new();
    fs::create_dir(fixture.outside("elsewhere")).unwrap();
    fs::write(fixture.outside("elsewhere/secret"), "UNIQUE-MARKER\n").unwrap();
    fixture.link("to-file", fixture.outside("elsewhere/secret"));
    fixture.link("to-folder", fixture.outside("elsewhere"));
    fixture.link("circle", ".");
    fixture.link("retargeted", "before");
    fixture.write("becomes-link", "file\n");
    fixture.link("becomes-file", "gone");

    fixture.create();
    assert_eq!(fixture.manifest()["schemaVersion"], 1);
    for name in ["to-file", "to-folder", "circle"] {
        assert_eq!(fixture.entry(name)["kind"], "symlink", "{name}");
    }
    assert_eq!(fixture.entry("circle")["target"], ".");
    for (name, outside) in [("to-file", "elsewhere/secret"), ("to-folder", "elsewhere")] {
        let target = fixture.outside(outside);
        assert_eq!(fixture.entry(name)["target"].as_str(), target.to_str());
    }
    assert_eq!(files(&fixture.copy().join("files")), ["becomes-link"]);

    fixture.link("retargeted", "after");
    fixture.link("becomes-link", "somewhere");
    fixture.remove("becomes-file");
    fixture.write("becomes-file", "now\n");
    let patch = fixture.diff();

    assert_eq!(
        part(&patch, "retargeted"),
        format!(
            "diff --git a/retargeted b/retargeted\nindex {}..{} 120000\n--- a/retargeted\n\
             +++ b/retargeted\n@@ -1 +1 @@\n-before\n\\ No newline at end of file\n+after\n\
             \\ No newline at end of file\n",
            sha256(b"before"),
            sha256(b"after"),
        )
    );
    for (name, old, new) in [
        ("becomes-link", "100644", "120000"),
        ("becomes-file", "120000", "100644"),
    ] {
        let removed = format!("deleted file mode {old}\n");
        let added = format!("new file mode {new}\n");
        let removed_at = patch.find(&removed).unwrap();
        assert!(patch[removed_at..].contains(&added), "{name}");
        assert_eq!(changed(&patch).iter().filter(|p| **p == name).count(), 2);
    }
    assert!(!patch.contains("UNIQUE-MARKER"));
}

// req: FR-TEC-006 AC 9
#[test]
fn a_folder_replaced_by_a_link_hides_its_files_and_reads_nothing_outside() {
    let fixture = Fixture::new();
    fixture.write("folder/file.txt", "inside\n");
    fixture.create();
    fs::create_dir(fixture.outside("elsewhere")).unwrap();
    fs::write(fixture.outside("elsewhere/file.txt"), "UNIQUE-MARKER\n").unwrap();

    fs::remove_dir_all(fixture.project().join("folder")).unwrap();
    fixture.link("folder", fixture.outside("elsewhere"));
    let patch = fixture.diff();

    assert_eq!(changed(&patch), ["folder", "folder/file.txt"]);
    assert!(part(&patch, "folder/file.txt").contains("deleted file mode 100644\n"));
    assert!(part(&patch, "folder").contains("new file mode 120000\n"));
    assert!(!patch.contains("UNIQUE-MARKER"));
}

// req: FR-TEC-006 AC 10
#[test]
fn a_binary_file_shows_its_hashes_and_no_content() {
    let fixture = Fixture::new();
    fixture.write("text.txt", "a\n");
    fixture.write("data.bin", b"\0one");
    fixture.write("gone.bin", b"\0gone");
    fixture.create();

    fixture.write("text.txt", "b\n");
    fixture.write("data.bin", b"\0two");
    fixture.remove("gone.bin");
    fixture.write("new.bin", b"\0new");
    let patch = fixture.diff();

    assert_eq!(
        part(&patch, "data.bin"),
        format!(
            "diff --git a/data.bin b/data.bin\nindex {}..{} 100644\n\
             Binary files a/data.bin and b/data.bin differ\n",
            sha256(b"\0one"),
            sha256(b"\0two"),
        )
    );
    assert!(part(&patch, "text.txt").contains(&format!(
        "index {}..{} 100644\n",
        sha256(b"a\n"),
        sha256(b"b\n")
    )));
    let zeros = "0".repeat(64);
    assert!(part(&patch, "new.bin").contains(&format!(
        "index {zeros}..{}\nBinary files /dev/null and b/new.bin differ\n",
        sha256(b"\0new")
    )));
    assert!(part(&patch, "gone.bin").contains(&format!(
        "index {}..{zeros}\nBinary files a/gone.bin and /dev/null differ\n",
        sha256(b"\0gone")
    )));
    fixture.write("data.bin", b"\0three");
    assert_ne!(fixture.diff(), patch);
}

// req: FR-TEC-006 AC 11
#[test]
fn the_text_parts_apply_with_git_to_the_old_state() {
    let long: String = (1..40).map(|number| format!("line {number}\n")).collect();
    let edited = long.replace("line 3\n", "three\n").replace("line 30\n", "");
    let old: [(&str, &str); 7] = [
        ("removed.txt", "gone\n"),
        ("old name.txt", "same\n"),
        ("no newline", "x"),
        ("empty-removed", ""),
        ("crlf.txt", "a\r\nb\r\n"),
        ("return.txt", "a\rb\nc\r"),
        ("long.txt", &long),
    ];
    let fixture = Fixture::new();
    let replay = Fixture::new();
    for (name, content) in old {
        fixture.write(name, content);
        replay.write(name, content);
    }
    fixture.create();

    fixture.write("added.txt", "new\n");
    fixture.remove("removed.txt");
    fs::rename(
        fixture.project().join("old name.txt"),
        fixture.project().join("new name.txt"),
    )
    .unwrap();
    fixture.write("no newline", "y");
    fixture.write("empty-added", "");
    fixture.remove("empty-removed");
    fixture.write("crlf.txt", "a\r\nB\r\n");
    fixture.write("return.txt", "a\rB\nC\r");
    fixture.write("long.txt", &edited);
    let patch = fixture.diff();

    assert!(!patch.contains("rename from"));
    assert!(part(&patch, "removed.txt").contains("+++ /dev/null\n"));
    assert!(part(&patch, "added.txt").contains("--- /dev/null\n+++ b/added.txt\n@@ -0,0 +1 @@\n"));
    assert!(part(&patch, "no newline").contains("--- a/no newline\t\n+++ b/no newline\t\n"));
    for empty in ["empty-added", "empty-removed"] {
        assert!(!part(&patch, empty).contains("---"), "{empty}");
    }
    assert!(part(&patch, "long.txt").matches("@@ -").count() == 2);

    fs::write(replay.outside("change.diff"), &patch).unwrap();
    let applied = Command::new("git")
        .args(["apply", "--whitespace=nowarn", "../change.diff"])
        .current_dir(replay.project())
        .env("GIT_CEILING_DIRECTORIES", replay.folder.path())
        .output()
        .unwrap();
    assert!(applied.status.success(), "{applied:?}");
    assert_eq!(files(&replay.project()), files(&fixture.project()));
    for name in files(&fixture.project()) {
        assert_eq!(
            fs::read(replay.project().join(&name)).unwrap(),
            fs::read(fixture.project().join(&name)).unwrap(),
            "{name}"
        );
    }
}

// req: FR-TEC-006 AC 12
#[test]
fn a_file_above_the_limit_is_recorded_but_not_copied() {
    const LARGE: u64 = 60_000_000;
    let fixture = Fixture::new();
    fixture.write(".gitignore", "unused\n");
    for number in 0..10 {
        fixture.sparse(&format!("small-{number}"), 46_000_000);
    }
    for name in ["large-1", "large-2", "large-3"] {
        fixture.sparse(name, LARGE);
    }

    assert_eq!(fixture.create(), 460_000_007);
    assert!(!fixture.copy().join("files/large-1").exists());
    let entry = fixture.entry("large-1");
    assert_eq!(entry["size"], LARGE);
    assert_eq!(entry["copied"], false);
    assert_eq!(entry["sha256"].as_str().map(str::len), Some(64));

    fixture.sparse("large-1", LARGE + 1);
    fixture.remove("large-2");
    fixture.sparse("large-4", LARGE);
    let patch = fixture.diff();

    assert_eq!(changed(&patch), ["large-1", "large-2", "large-4"]);
    assert_eq!(patch.matches("Binary files ").count(), 3);
    assert!(!patch.contains("@@"));
    let old = entry["sha256"].as_str().unwrap();
    let zeros = |size: u64| sha256(&vec![0; usize::try_from(size).unwrap()]);
    let (grown, absent) = (zeros(LARGE + 1), "0".repeat(64));
    for (name, index) in [
        ("large-1", format!("index {old}..{grown} 100644\n")),
        ("large-2", format!("index {old}..{absent}\n")),
        ("large-4", format!("index {absent}..{old}\n")),
    ] {
        assert!(part(&patch, name).contains(&index), "{name}: {patch}");
    }

    let other = Fixture::new();
    other.sparse("exact", MAXIMUM_FILE_SIZE);
    other.write("small", "text\n");
    other.sparse("large", LARGE);
    other.create();
    assert_eq!(other.entry("exact")["copied"], true);

    other.write(
        "small",
        "t".repeat(usize::try_from(MAXIMUM_FILE_SIZE).unwrap() + 1),
    );
    other.write("large", "text\n");
    let patch = other.diff();

    assert_eq!(changed(&patch), ["large", "small"]);
    assert_eq!(patch.matches("Binary files ").count(), 2);
    assert!(!patch.contains("@@"));
}

// req: FR-TEC-006 AC 13
#[test]
fn refuses_copies_above_the_total_before_anything_is_written() {
    let fixture = Fixture::new();
    for number in 0..12 {
        fixture.sparse(&format!("file-{number:02}"), MAXIMUM_FILE_SIZE - number);
    }

    let error = fixture.create_with(&[]).unwrap_err();

    assert_eq!(error.key().name(), "snapshot-too-large");
    let Error::TooLarge { size, largest } = error else {
        panic!("{error:?}");
    };
    assert_eq!(size, 599_999_934);
    let names: Vec<&str> = largest.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["file-00", "file-01", "file-02"]);
    assert_eq!(files(&fixture.copy()), Vec::<String>::new());
}

#[test]
fn a_comparison_past_its_time_limit_gives_no_result() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "one\ntwo\n");
    fixture.create();
    fixture.write("a.txt", "two\none\n");

    let late = fixture.diff_limited(Duration::ZERO).unwrap_err();
    assert_eq!(late.key().name(), "snapshot-diff-timeout");

    // The limit passes at every point in turn, also in the middle of the line comparison.
    let results: Vec<bool> = (1..=12)
        .map(|passes| {
            let mut checks = 0;
            let mut expired = || {
                checks += 1;
                checks == passes
            };
            let time = Time {
                deadline: Instant::now() + DIFF_TIME_LIMIT,
                expired: &mut expired,
            };
            match compare(&fixture.copy(), &fixture.project(), &[], time) {
                Ok(_) => true,
                Err(Error::DiffTimeout) => false,
                Err(error) => panic!("{error:?}"),
            }
        })
        .collect();
    let failing = results.iter().take_while(|finished| !**finished).count();
    assert!(failing >= 4 && failing < results.len(), "{results:?}");
    assert!(results[failing..].iter().all(|finished| *finished));
}

impl Fixture {
    fn diff_limited(&self, limit: Duration) -> Result<Vec<u8>> {
        diff(&self.copy(), &self.project(), &[], limit)
    }
}

// req: FR-TEC-006 AC 15
#[test]
fn a_damaged_snapshot_is_refused_and_an_extra_file_is_not_noticed() {
    let damages: [fn(&Fixture); 4] = [
        |fixture| fs::write(fixture.copy().join("manifest.json"), "{").unwrap(),
        |fixture| fs::remove_file(fixture.copy().join("files/a.txt")).unwrap(),
        |fixture| fs::write(fixture.copy().join("files/a.txt"), "on").unwrap(),
        |fixture| {
            fs::write(fixture.copy().join("files/a.txt"), "ONE\n").unwrap();
            fixture.write("a.txt", "ONE\n");
        },
    ];
    for damage in damages {
        let fixture = Fixture::new();
        fixture.write("a.txt", "one\n");
        fixture.create();
        verify(&fixture.copy()).unwrap();

        damage(&fixture);

        let error = fixture.diff_with(&[]).unwrap_err();
        assert_eq!(error.key().name(), "snapshot-invalid", "{error:?}");
        assert!(verify(&fixture.copy()).is_err());
    }
    let fixture = Fixture::new();
    fixture.write("a.txt", "one\n");
    fixture.create();
    fs::write(fixture.copy().join("files/unrecorded"), "x").unwrap();
    assert_eq!(fixture.diff(), "");
}

#[test]
fn a_manifest_that_leaves_the_project_is_refused() {
    let entry = |path: &str| {
        format!(
            r#"{{"schemaVersion":1,"defaultIgnore":false,"entries":[{{{path},"kind":"symlink","target":"x"}}]}}"#
        )
    };
    for manifest in [
        entry(r#""path":"../a""#),
        entry(r#""path":"/a""#),
        entry(r#""pathHex":"2e2e""#),
        entry(r#""pathHex":"f""#),
        entry(r#""pathHex":"zz""#),
        entry(r#""path":"a\u0000""#),
        entry(r#""path":"a""#).replace(r#""target":"x""#, r#""targetHex":"0""#),
    ] {
        let fixture = Fixture::new();
        fs::write(fixture.copy().join("manifest.json"), &manifest).unwrap();

        assert!(
            matches!(fixture.diff_with(&[]), Err(Error::Invalid { .. })),
            "{manifest}"
        );
        assert!(verify(&fixture.copy()).is_err(), "{manifest}");
    }
}

// req: FR-TEC-006 AC 16
#[test]
fn everything_is_on_disk_before_the_snapshot_moves_into_place() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "one\n");
    fixture.write("sub/deep/b.txt", "two\n");
    let work = fixture.copy();
    fs::create_dir_all(&work).unwrap();
    let project_folder = fixture.outside("argani-project");
    fs::create_dir(&project_folder).unwrap();
    self::marker(&fixture, Status::Reserved)
        .write(&project_folder)
        .unwrap();
    let marker = marker(&fixture, Status::Ready);

    let (result, steps) = record(|| {
        create(&fixture.project(), &[], &work, &mut || false)?;
        locked(&fixture, |lock| {
            publish(&work, &project_folder, &marker, lock)
        })
    });
    result.unwrap();

    let moved = steps
        .iter()
        .position(|step| {
            step.operation == Operation::Rename && step.path == snapshot_folder(&project_folder)
        })
        .unwrap();
    let done = |operation, path: &Path| {
        steps[..moved]
            .iter()
            .position(|step| step.operation == operation && step.path == path)
    };
    for file in ["files/a.txt", "files/sub/deep/b.txt", "manifest.json"] {
        assert!(
            done(Operation::SyncFile, &work.join(file)).is_some(),
            "{file}"
        );
    }
    let order: Vec<_> = ["files/sub/deep", "files/sub", "files", ""]
        .iter()
        .map(|folder| {
            let folder = if folder.is_empty() {
                work.clone()
            } else {
                work.join(folder)
            };
            done(Operation::SyncDirectory, &folder).unwrap()
        })
        .collect();
    assert!(order.is_sorted(), "{order:?}");
    // `ready` is written only once the folder is in place (FR-BRD-021 AC 9).
    let marker_file = project_folder.join("snapshot.json");
    let written = steps.iter().position(|step| step.path == marker_file);
    assert!(written.unwrap() > moved, "{steps:?}");
}

// req: FR-TEC-006 AC 17
#[test]
fn default_patterns_are_judged_once_when_the_snapshot_is_made() {
    let fixture = Fixture::new();
    fixture.write(".ignore", "x\n");
    fixture.write(".venv/.gitignore", "*\n");
    fixture.write(".pytest_cache/.gitignore", "*\n");
    fixture.write("node_modules/a.js", "x\n");
    fixture.create();
    assert_eq!(fixture.manifest()["defaultIgnore"], true);
    assert_eq!(fixture.recorded(), [".ignore"]);

    fixture.write(".gitignore", "!dist/\n");
    fixture.write("dist/new.js", "x\n");
    assert_eq!(changed(&fixture.diff()), [".gitignore", "dist/new.js"]);

    let own = Fixture::new();
    own.write(".gitignore", "other\n");
    own.write("build/old", "x\n");
    own.create();
    assert_eq!(own.manifest()["defaultIgnore"], false);
    own.remove(".gitignore");
    own.write("build/new", "x\n");
    assert_eq!(changed(&own.diff()), [".gitignore", "build/new"]);
}

// req: FR-TEC-006 AC 18
#[test]
fn snapshot_ignore_is_anchored_at_the_root_and_wins() {
    let fixture = Fixture::new();
    fixture.write(".gitignore", "!a.log\nsecret.txt\n");
    for name in ["a.log", "secret.txt", "out/x", "sub/out/x"] {
        fixture.write(name, "x\n");
    }

    fixture
        .create_with(&["*.log", "!secret.txt", "/out/"])
        .unwrap();

    assert_eq!(
        fixture.recorded(),
        [".gitignore", "secret.txt", "sub/out/x"]
    );
}

// req: FR-TEC-006 AC 19
#[test]
fn an_ignore_file_that_is_a_link_is_not_read() {
    let fixture = Fixture::new();
    fs::write(fixture.outside("rules"), "secret.txt\n").unwrap();
    fixture.link(".gitignore", fixture.outside("rules"));
    fixture.write("secret.txt", "one\n");
    fixture.create();
    assert_eq!(fixture.entry(".gitignore")["kind"], "symlink");
    assert_eq!(fixture.manifest()["defaultIgnore"], true);
    assert_eq!(fixture.recorded(), [".gitignore", "secret.txt"]);

    fixture.write("secret.txt", "two\n");
    let patch = fixture.diff();

    assert_eq!(changed(&patch), ["secret.txt"]);
    assert!(
        patch.ends_with("-one\n+two\n") && !patch.contains("new file mode"),
        "{patch}"
    );
}

// req: FR-TEC-006 AC 20
#[test]
fn names_are_quoted_as_git_does_and_ordered_by_their_bytes() {
    let odd = "q\"b\\t\tn\nx";
    let other = std::ffi::OsString::from_vec(b"bytes-\xff".to_vec());
    let target = std::ffi::OsString::from_vec(b"to-\xff".to_vec());
    let fixture = Fixture::new();
    for name in [odd, "B", "a", "caf\u{e9}", "to-folder", "to-pipe"] {
        fixture.write(name, "one\n");
    }
    let bytes = cfg!(target_os = "linux");
    if bytes {
        fs::write(fixture.project().join(&other), "one\n").unwrap();
        fixture.link("bytes-link", &target);
    }
    let pipe = |name: &str| {
        let status = Command::new("mkfifo")
            .arg(fixture.project().join(name))
            .status();
        assert!(status.unwrap().success());
    };
    pipe("early-pipe");

    fixture.create();

    assert!(!fixture.recorded().contains(&"early-pipe".to_owned()));
    let manifest = fixture.manifest().to_string();
    for hexed in [r#""pathHex":"62797465732dff""#, r#""targetHex":"746f2dff""#] {
        assert_eq!(manifest.contains(hexed), bytes, "{manifest}");
    }

    for name in [odd, "B", "a", "caf\u{e9}"] {
        fixture.write(name, "two\n");
    }
    if bytes {
        fs::write(fixture.project().join(&other), "two\n").unwrap();
    }
    fixture.remove("to-folder");
    fs::create_dir(fixture.project().join("to-folder")).unwrap();
    fixture.remove("to-pipe");
    pipe("to-pipe");
    let patch = fixture.diff();

    let heads: Vec<&str> = patch
        .lines()
        .filter(|line| line.starts_with("diff --git "))
        .collect();
    assert_eq!(
        heads,
        [
            "diff --git a/B b/B",
            "diff --git a/a b/a",
            "diff --git \"a/bytes-\\377\" \"b/bytes-\\377\"",
            "diff --git a/caf\u{e9} b/caf\u{e9}",
            "diff --git \"a/q\\\"b\\\\t\\tn\\nx\" \"b/q\\\"b\\\\t\\tn\\nx\"",
            "diff --git a/to-folder b/to-folder",
            "diff --git a/to-pipe b/to-pipe",
        ]
        .into_iter()
        .filter(|head| bytes || !head.contains("bytes-"))
        .collect::<Vec<_>>()
    );
    assert_eq!(patch.matches("deleted file mode 100644\n").count(), 2);
    assert_eq!(fixture.diff(), patch);
    assert_eq!(
        quoted("", "\u{7}\u{8}\u{b}\u{c}\r\u{1}\u{85}".as_bytes()),
        r#""\a\b\v\f\r\001\302\205""#
    );
}

// req: FR-TEC-006 AC 21
#[cfg(target_os = "linux")]
#[test]
fn a_name_that_the_argani_home_refuses_is_an_error_that_quotes_it() {
    let fixture = Fixture::new();
    let name = std::ffi::OsString::from_vec(b"bad-\xff".to_vec());
    fs::write(fixture.project().join(name), "x\n").unwrap();

    let error = argani_platform::test_interface::refuse_non_utf8_names(|| fixture.create_with(&[]))
        .unwrap_err();

    assert_eq!(error.key().name(), "io-error");
    let Error::Io { file, .. } = error else {
        panic!("{error:?}");
    };
    assert_eq!(file, "\"bad-\\377\"");
    assert!(!fixture.copy().join("manifest.json").exists());
}

#[test]
fn reports_what_it_cannot_read_or_write() {
    let lock = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let io_error = |result: Result<u64>| assert!(matches!(result, Err(Error::Io { .. })));

    let fixture = Fixture::new();
    fixture.write("a.txt", "one\n");
    fixture.write("sub/b.txt", "two\n");
    // A folder of the project that cannot be listed.
    lock(&fixture.project().join("sub"), 0o000);
    io_error(fixture.create_with(&[]));
    lock(&fixture.project().join("sub"), 0o700);
    // A file of the project that cannot be read, small and large.
    fixture.mode("a.txt", 0o000);
    io_error(fixture.create_with(&[]));
    fixture.mode("a.txt", 0o600);
    fs::remove_dir_all(fixture.copy()).unwrap();
    fs::create_dir(fixture.copy()).unwrap();
    // A destination that cannot take files.
    lock(&fixture.copy(), 0o500);
    io_error(fixture.create_with(&[]));
    lock(&fixture.copy(), 0o700);
    fs::create_dir(fixture.copy().join("files")).unwrap();
    lock(&fixture.copy().join("files"), 0o500);
    io_error(fixture.create_with(&[]));
    lock(&fixture.copy().join("files"), 0o700);
    fs::create_dir(fixture.copy().join("manifest.json")).unwrap();
    io_error(fixture.create_with(&[]));

    let fixture = Fixture::new();
    fixture.write("sub/a.txt", "one\n");
    fixture.create();
    // Readable but not searchable: the names are listed, the files cannot be reached.
    lock(&fixture.project().join("sub"), 0o000);
    assert!(matches!(fixture.diff_with(&[]), Err(Error::Io { .. })));
    lock(&fixture.project().join("sub"), 0o700);
    fixture.mode("sub/a.txt", 0o000);
    assert!(matches!(fixture.diff_with(&[]), Err(Error::Io { .. })));
}

#[test]
fn reports_what_fails_during_a_comparison() {
    let lock = |path: &Path, mode| {
        fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    };
    let fixture = Fixture::new();
    fixture.write("sub/a.txt", "one\n");
    fixture.create();
    let folder = fixture.project().join("sub");

    // Listed but not reachable: by the walk, and by the comparison when the folder is ignored.
    lock(&folder, 0o600);
    for ignore in [&[][..], &["sub/"]] {
        assert!(matches!(fixture.diff_with(ignore), Err(Error::Io { .. })));
    }
    lock(&folder, 0o700);
    // A copy that has the right size but cannot be read.
    lock(&fixture.copy().join("files/sub/a.txt"), 0o000);
    assert!(matches!(fixture.diff_with(&[]), Err(Error::Invalid { .. })));

    struct Broken;
    impl io::Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
            Err(io::ErrorKind::Other.into())
        }
    }
    let mut never = || false;
    let mut time = Time {
        deadline: Instant::now(),
        expired: &mut never,
    };
    let failed = |_| Error::DiffTimeout;
    assert!(load(&mut Broken, &mut time, &failed).is_err());
    // A new file that is gone before it is read changes nothing.
    let mut patch = Vec::new();
    patch::write(&mut patch, b"gone", None, None, &mut time).unwrap();
    assert_eq!(patch, b"");
}

fn marker(fixture: &Fixture, status: Status) -> Marker {
    Marker {
        schema_version: SCHEMA_VERSION,
        task: "DOC-3".to_owned(),
        work_tree: fixture.project(),
        revision: 0,
        status,
        work_dir: (status == Status::Reserved).then(|| WORK.to_owned()),
        created_at: "2026-12-04T09:30:00.000Z".to_owned(),
        size_bytes: Some(4),
        other: serde_json::Map::new(),
    }
}

/// Runs `action` under the lock of a project.
fn locked<T>(fixture: &Fixture, action: impl FnOnce(&LockGuard) -> T) -> T {
    let locks = ActionLocks::new(fixture.outside("home"));
    let project = Lock::Project {
        project: "DOC".to_owned(),
    };
    let holder = Holder {
        pid: std::process::id(),
        action: "test".to_owned(),
        task: None,
        session: None,
        since: "2026-12-12T09:30:00.000Z".to_owned(),
    };
    action(&locks.acquire(&project, &holder).unwrap())
}

#[test]
fn publishes_replaces_and_removes_the_snapshot_of_a_project() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "one\n");
    let project_folder = fixture.outside("argani-project");
    fs::create_dir(&project_folder).unwrap();
    let usable = |task: &str, root: &Path| Marker::check_usable(&project_folder, task, root);
    assert_eq!(Marker::read(&project_folder).unwrap(), None);
    assert!(usable("DOC-3", &fixture.project()).is_err());
    locked(&fixture, |lock| remove(&project_folder, lock)).unwrap();

    let reserved = marker(&fixture, Status::Reserved);
    reserved.write(&project_folder).unwrap();
    assert_eq!(
        Marker::read(&project_folder).unwrap(),
        Some(reserved.clone())
    );
    // Its folder is not built yet.
    assert!(usable("DOC-3", &fixture.project()).is_err());

    let ready = marker(&fixture, Status::Ready);
    for _ in 0..2 {
        reserved.write(&project_folder).unwrap();
        let work = fixture.copy();
        fs::create_dir_all(&work).unwrap();
        create(&fixture.project(), &[], &work, &mut || false).unwrap();
        locked(&fixture, |lock| {
            publish(&work, &project_folder, &ready, lock)
        })
        .unwrap();
        // A snapshot that is ready is replaced only after it is reserved again.
        let again = locked(&fixture, |lock| {
            publish(&work, &project_folder, &ready, lock)
        });
        assert!(matches!(again, Err(Error::Invalid { .. })));
        usable("DOC-3", &fixture.project()).unwrap();
    }
    assert!(usable("DOC-4", &fixture.project()).is_err());
    assert!(usable("DOC-3", &fixture.outside("elsewhere")).is_err());

    locked(&fixture, |lock| remove(&project_folder, lock)).unwrap();
    assert!(!snapshot_folder(&project_folder).exists());
    assert_eq!(Marker::read(&project_folder).unwrap(), None);
    assert_eq!(fs::read_dir(&project_folder).unwrap().count(), 2);
    fs::write(project_folder.join("project.json"), "{}").unwrap();
    empty_trash(&project_folder);
    empty_trash(&fixture.outside("missing"));
    assert_eq!(files(&project_folder), ["project.json"]);
}

#[test]
fn reports_a_project_folder_that_refuses_changes() {
    let fixture = Fixture::new();
    let project_folder = fixture.outside("argani-project");
    fs::create_dir(&project_folder).unwrap();
    let ready = marker(&fixture, Status::Ready);
    let io_error = |result: Result<()>| assert!(matches!(result, Err(Error::Io { .. })));
    let file = project_folder.join("snapshot.json");

    fs::write(&file, "{").unwrap();
    assert!(matches!(
        Marker::read(&project_folder),
        Err(Error::Invalid { .. })
    ));
    assert!(Marker::check_usable(&project_folder, "DOC-3", &fixture.project()).is_err());
    fs::remove_file(&file).unwrap();

    fs::create_dir(&file).unwrap();
    assert!(matches!(
        Marker::read(&project_folder),
        Err(Error::Io { .. })
    ));
    io_error(ready.write(&project_folder));
    io_error(locked(&fixture, |lock| remove(&project_folder, lock)));
    fs::remove_dir(&file).unwrap();

    // A work folder that is not there.
    marker(&fixture, Status::Reserved)
        .write(&project_folder)
        .unwrap();
    let publish_from = |work: PathBuf| {
        locked(&fixture, |lock| {
            publish(&work, &project_folder, &ready, lock)
        })
    };
    io_error(publish_from(fixture.outside("missing").join(WORK)));
    marker(&fixture, Status::Reserved)
        .write(&project_folder)
        .unwrap();

    fs::create_dir(snapshot_folder(&project_folder)).unwrap();
    let lock = |mode| {
        fs::set_permissions(&project_folder, fs::Permissions::from_mode(mode)).unwrap();
    };
    lock(0o500);
    io_error(locked(&fixture, |lock| remove(&project_folder, lock)));
    io_error(publish_from(fixture.copy()));
    lock(0o700);
}

// req: FR-TEC-006 AC 9
#[test]
fn a_folder_replaced_by_a_link_during_the_comparison_reads_nothing_outside() {
    let fixture = Fixture::new();
    fixture.write("folder/file.txt", "inside\n");
    fixture.write("folder/new-later", "x\n");
    fixture.create();
    fixture.write("folder/file.txt", "changed\n");
    fs::create_dir(fixture.outside("elsewhere")).unwrap();
    fs::write(fixture.outside("elsewhere/file.txt"), "UNIQUE-MARKER\n").unwrap();

    // The first check comes after the project is listed and before its files are read.
    let mut swapped = false;
    let mut expired = || {
        if !swapped {
            swapped = true;
            fs::remove_dir_all(fixture.project().join("folder")).unwrap();
            fixture.link("folder", fixture.outside("elsewhere"));
        }
        false
    };
    let time = Time {
        deadline: Instant::now() + DIFF_TIME_LIMIT,
        expired: &mut expired,
    };
    let patch = compare(&fixture.copy(), &fixture.project(), &[], time).unwrap();

    assert!(!String::from_utf8_lossy(&patch).contains("UNIQUE-MARKER"));
}

#[test]
fn a_name_with_a_space_gets_no_tab_after_dev_null() {
    let fixture = Fixture::new();
    fixture.write("old name", "x\n");
    fixture.create();
    fixture.remove("old name");
    fixture.write("new name", "y\n");

    let patch = fixture.diff();

    assert!(
        patch.contains("--- /dev/null\n+++ b/new name\t\n"),
        "{patch}"
    );
    assert!(
        patch.contains("--- a/old name\t\n+++ /dev/null\n"),
        "{patch}"
    );
}

#[test]
fn braces_in_an_ignore_file_are_literal_as_in_git() {
    let fixture = Fixture::new();
    fixture.write(".gitignore", "{a,b}.txt\nc\\{d}\n[{]e\n");
    for name in ["a.txt", "b.txt", "{a,b}.txt", "c{d}", "{e", "kept"] {
        fixture.write(name, "x\n");
    }

    fixture.create();

    assert_eq!(fixture.recorded(), [".gitignore", "a.txt", "b.txt", "kept"]);
}

#[test]
fn an_ignore_file_that_cannot_be_read_stops_the_snapshot() {
    for folder in ["", "sub/"] {
        let fixture = Fixture::new();
        let ignore = format!("{folder}.gitignore");
        fixture.write(&ignore, "secret.env\n");
        fixture.write(&format!("{folder}secret.env"), "x\n");
        fixture.mode(&ignore, 0o000);

        // Left out of the copy itself, so only its rules are missing.
        let error = fixture.create_with(&[".gitignore"]).unwrap_err();

        assert_eq!(error.key().name(), "io-error", "{folder}");
        let copy = fixture.copy().join(format!("files/{folder}secret.env"));
        assert!(!copy.exists());
    }
}

#[test]
fn a_file_of_a_newer_version_is_reported_and_never_overwritten() {
    let fixture = Fixture::new();
    let newer = r#"{"schemaVersion":2,"something":"else"}"#;
    fs::write(fixture.copy().join("manifest.json"), newer).unwrap();
    for error in [
        fixture.diff_with(&[]).unwrap_err(),
        verify(&fixture.copy()).unwrap_err(),
    ] {
        assert_eq!(error.key().name(), "home-schema-newer");
    }
    let project_folder = fixture.outside("argani-project");
    fs::create_dir(&project_folder).unwrap();
    fs::write(project_folder.join("snapshot.json"), newer).unwrap();
    assert_eq!(
        Marker::read(&project_folder).unwrap_err().key().name(),
        "home-schema-newer"
    );
    assert!(
        marker(&fixture, Status::Ready)
            .write(&project_folder)
            .is_err()
    );
    let ready = marker(&fixture, Status::Ready);
    for result in [
        locked(&fixture, |lock| {
            publish(&fixture.copy(), &project_folder, &ready, lock)
        }),
        locked(&fixture, |lock| remove(&project_folder, lock)),
    ] {
        assert_eq!(result.unwrap_err().key().name(), "home-schema-newer");
    }
    assert_eq!(
        fs::read_to_string(project_folder.join("snapshot.json")).unwrap(),
        newer
    );
}

// req: FR-TEC-006 AC 9
#[test]
fn what_changes_after_it_is_listed_is_not_followed_and_what_is_gone_is_left_out() {
    let fixture = Fixture::new();
    fixture.write("folder/file.txt", "inside\n");
    fixture.write("gone.txt", "x\n");
    fixture.write("kept.txt", "x\n");
    fixture.write("piped.txt", "x\n");
    fixture.link("was-link", "kept.txt");
    fs::create_dir(fixture.outside("elsewhere")).unwrap();
    fs::write(fixture.outside("elsewhere/file.txt"), "UNIQUE-MARKER\n").unwrap();
    let found = walk(&fixture.project(), &[], true, &|_| false, &mut || Ok(())).unwrap();
    fs::remove_dir_all(fixture.project().join("folder")).unwrap();
    fixture.link("folder", fixture.outside("elsewhere"));
    fixture.remove("gone.txt");
    fixture.remove("piped.txt");
    fixture.pipe("piped.txt");
    fixture.remove("was-link");
    fixture.write("was-link", "longer than the name of the target\n");

    copy(
        &fixture.project(),
        found,
        true,
        &fixture.copy(),
        &mut || false,
    )
    .unwrap();

    assert_eq!(fixture.recorded(), ["kept.txt", "was-link"]);
    assert_eq!(
        fs::read_to_string(fixture.copy().join("files/was-link")).unwrap(),
        "longer than the name of the target\n"
    );
    assert!(!fixture.copy().join("files/folder").exists());
}

#[test]
fn the_time_limit_also_stops_the_listing_and_the_check_of_the_copies() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "one\n");
    fixture.create();
    for allowed in 0..4 {
        let mut checks = 0;
        let mut expired = || {
            checks += 1;
            checks > allowed
        };
        let time = Time {
            deadline: Instant::now() + DIFF_TIME_LIMIT,
            expired: &mut expired,
        };
        let result = compare(&fixture.copy(), &fixture.project(), &[], time);
        assert!(matches!(result, Err(Error::DiffTimeout)), "{allowed}");
    }
}

#[test]
fn fields_of_a_later_binary_survive_a_rewrite_of_the_marker() {
    let fixture = Fixture::new();
    let project_folder = fixture.outside("argani-project");
    fs::create_dir(&project_folder).unwrap();
    let mut later = marker(&fixture, Status::Reserved);
    later.other.insert("addedLater".to_owned(), Value::from(7));
    later.write(&project_folder).unwrap();

    let mut read = Marker::read(&project_folder).unwrap().unwrap();
    read.status = Status::Ready;
    read.write(&project_folder).unwrap();

    let text = fs::read_to_string(project_folder.join("snapshot.json")).unwrap();
    assert!(text.contains(r#""addedLater":7"#), "{text}");
}

#[test]
fn a_nul_byte_counts_only_within_the_first_8000_bytes() {
    for (at, binary) in [(7999, true), (8000, false)] {
        let fixture = Fixture::new();
        fixture.create();
        let mut content = vec![b'a'; 8001];
        content[at] = 0;
        fs::write(fixture.project().join("file"), content).unwrap();

        assert_eq!(fixture.diff().contains("Binary files"), binary, "{at}");
    }
}

#[test]
fn a_hunk_shows_three_lines_of_context_on_each_side() {
    let fixture = Fixture::new();
    fixture.write("a.txt", "1\n2\n3\n4\n5\n6\n7\n8\n9\n");
    fixture.create();
    fixture.write("a.txt", "1\n2\n3\n4\nfive\n6\n7\n8\n9\n");

    let patch = fixture.diff();

    assert!(
        patch.ends_with("@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+five\n 6\n 7\n 8\n"),
        "{patch}"
    );
}

#[test]
fn exactly_the_largest_total_is_allowed_and_one_byte_more_is_not() {
    let fixture = Fixture::new();
    for number in 1..=10 {
        let file = File::create(fixture.project().join(format!("sparse-{number}"))).unwrap();
        file.set_len(MAXIMUM_FILE_SIZE).unwrap();
    }
    let listed = || walk(&fixture.project(), &[], true, &|_| false, &mut || Ok(())).unwrap();
    check_size(&listed()).unwrap();

    fixture.write("one-more", "x");

    assert!(matches!(
        check_size(&listed()),
        Err(Error::TooLarge {
            size: 500_000_001,
            ..
        })
    ));
}

#[test]
fn what_vanishes_while_the_project_is_listed_is_left_out() {
    // After the folder itself is listed, and after its first file.
    for gone_at in [2, 3] {
        let fixture = Fixture::new();
        for name in ["sub/a", "sub/b", "sub/c"] {
            fixture.write(name, "x\n");
        }
        let mut calls = 0;
        let found = walk(&fixture.project(), &[], true, &|_| false, &mut || {
            calls += 1;
            if calls == gone_at {
                fs::remove_dir_all(fixture.project().join("sub")).unwrap();
            }
            Ok(())
        });

        assert!(found.unwrap().is_empty(), "{gone_at}");
    }
}

#[test]
fn a_folder_that_cannot_be_listed_is_named_in_the_error() {
    let fixture = Fixture::new();
    fixture.write("sub/a", "x\n");
    fixture.mode("sub", 0o000);
    let error = fixture.create_with(&[]).unwrap_err();
    fixture.mode("sub", 0o700);

    let Error::Io { file, .. } = error else {
        panic!("{error:?}");
    };
    assert!(file.ends_with("/sub"), "{file}");
    // An error that names no file is told of the project.
    let nameless = ignore::Error::Io(io::ErrorKind::Other.into());
    assert_eq!(path_of(&nameless), None);
}

#[test]
fn a_recorded_file_that_is_now_an_unreadable_pipe_or_folder_is_removed() {
    let fixture = Fixture::new();
    fixture.write("now-folder", "one\n");
    fixture.write("now-pipe", "one\n");
    fixture.create();
    fixture.remove("now-folder");
    fixture.remove("now-pipe");
    fs::create_dir(fixture.project().join("now-folder")).unwrap();
    fixture.pipe("now-pipe");
    fixture.mode("now-folder", 0o000);
    fixture.mode("now-pipe", 0o000);

    let patch = fixture.diff_with(&[]);
    fixture.mode("now-folder", 0o700);

    let patch = String::from_utf8(patch.unwrap()).unwrap();
    assert_eq!(changed(&patch), ["now-folder", "now-pipe"]);
    assert_eq!(patch.matches("deleted file mode 100644\n").count(), 2);
}

#[test]
fn a_line_comparison_that_ran_past_the_time_limit_is_thrown_away() {
    let side = |content: &str| patch::Side {
        mode: patch::Mode::File,
        sha256: sha256(content.as_bytes()),
        content: Some(content.into()),
    };
    // The only check of a comparison that is written from memory comes after the line comparison.
    let mut expired = || true;
    let mut time = Time {
        deadline: Instant::now(),
        expired: &mut expired,
    };
    let (old, new) = (side("a\n"), side("b\n"));

    let result = patch::write(&mut Vec::new(), b"f", Some(&old), Some(&new), &mut time);

    assert!(matches!(result, Err(Error::DiffTimeout)));
}

fn rerun_the_first_test(path: &std::ffi::OsStr) {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "snapshot::tests::a_change_of_one_file_is_the_whole_diff_and_the_project_stays_as_it_was",
        ])
        .env("PATH", path)
        .output()
        .unwrap();

    let report = String::from_utf8_lossy(&output.stdout);
    assert!(report.contains("1 passed"), "{output:?}");
}

#[test]
fn names_the_new_path_of_a_renamed_or_copied_file() {
    let diff = "diff --git a/old.rs b/newer.rs\nrename from old.rs\nrename to newer.rs\n\
        diff --git a/ab.rs b/cd.rs\ncopy from ab.rs\ncopy to cd.rs\n\
        diff --git a/same.rs b/same.rs\n";

    assert_eq!(
        changed_paths(diff.as_bytes()),
        ["newer.rs", "cd.rs", "same.rs"]
    );
}

// req: FR-TEC-006 AC 1
#[test]
fn a_snapshot_is_made_and_compared_without_git_on_the_path() {
    rerun_the_first_test("".as_ref());
}

// The only program on the path is a `git` that records that it was run.
// req: FR-TEC-006 AC 2
#[test]
fn a_snapshot_is_made_and_compared_without_running_git() {
    let folder = tempfile::tempdir().unwrap();
    let git = folder.path().join("git");
    fs::write(&git, "#!/bin/sh\n: > \"$0.ran\"\n").unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();

    // It does record: a folder that forbids execution would pass the test for nothing.
    assert!(Command::new(&git).status().unwrap().success());
    fs::remove_file(folder.path().join("git.ran")).unwrap();

    rerun_the_first_test(folder.path().as_os_str());

    assert!(!folder.path().join("git.ran").exists());
}

#[test]
fn stops_a_copy_at_the_next_entry_or_block() {
    let fixture = Fixture::new();
    fixture.write("a.txt", b"a");
    fixture.write("b.bin", vec![7; 1_000_000]);
    let total = {
        let mut asked = 0;
        let copy = fixture.copy();
        create(&fixture.project(), &[], &copy, &mut || {
            asked += 1;
            false
        })
        .unwrap();
        let _ = fs::remove_dir_all(&copy);
        asked
    };
    // Far more than once a file: the large one is asked about block by block.
    assert!(total > 20, "{total}");
    for stop_at in [1, total / 2] {
        let mut asked = 0;
        let copy = fixture.copy();
        let result = create(&fixture.project(), &[], &copy, &mut || {
            asked += 1;
            asked >= stop_at
        });
        assert!(matches!(result, Err(Error::Io { .. })), "{result:?}");
        assert!(asked < total);
        let _ = fs::remove_dir_all(&copy);
    }
}

#[test]
fn publishes_only_over_the_reservation_of_the_same_task_and_work_folder() {
    let fixture = Fixture::new();
    let project_folder = fixture.outside("argani-project");
    fs::create_dir(&project_folder).unwrap();
    let ready = marker(&fixture, Status::Ready);
    let own = marker(&fixture, Status::Reserved);
    let of_another_task = Marker {
        task: "DOC-4".to_owned(),
        ..own.clone()
    };
    let of_another_run = Marker {
        work_dir: Some("fedcba9876543210".to_owned()),
        ..own
    };
    for found in [of_another_task, of_another_run] {
        found.write(&project_folder).unwrap();
        let result = locked(&fixture, |lock| {
            publish(&fixture.copy(), &project_folder, &ready, lock)
        });
        assert!(matches!(result, Err(Error::Invalid { .. })), "{result:?}");
        assert_eq!(Marker::read(&project_folder).unwrap(), Some(found));
        assert!(!snapshot_folder(&project_folder).exists());
    }
}
