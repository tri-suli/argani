//! Writes that survive a killed process. Every file Argani writes goes through here.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;
use std::time::{Duration, Instant};

use crate::{Operation, clock, completed};

const TEMPORARY_PREFIX: &str = ".tmp-";
/// How long an unfinished line must stop growing to count as cut off. A busy machine can pause a
/// writer in the middle of its line for several milliseconds.
const CUT_OFF_AFTER: Duration = Duration::from_millis(50);
const TEMPORARY_LIFETIME: Duration = Duration::from_secs(60 * 60);

/// Creates a folder and its missing parents with mode 0700. Existing folders keep their mode.
pub fn create_directory(path: &Path) -> io::Result<()> {
    let missing: Vec<&Path> = path
        .ancestors()
        .take_while(|folder| !folder.as_os_str().is_empty() && !folder.is_dir())
        .collect();
    for folder in missing.into_iter().rev() {
        match fs::DirBuilder::new().mode(0o700).create(folder) {
            Ok(()) => completed(Operation::CreateDirectory, folder),
            // Another process was faster.
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists && folder.is_dir() => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// Replaces `path` as a whole: readers see the old or the new content, never a part of it.
/// The mode of an existing file is kept. `sync_directory` also makes the new name durable;
/// an error from that last step is returned although the new content is already in place.
pub fn write_atomic(path: &Path, contents: &[u8], sync_directory: bool) -> io::Result<()> {
    let directory = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    remove_stale_temporaries(directory);
    let permissions = match fs::metadata(path) {
        Ok(metadata) => Some(metadata.permissions()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => None,
        Err(error) => return Err(error),
    };
    let temporary = directory.join(format!(
        "{TEMPORARY_PREFIX}{}-{:016x}",
        std::process::id(),
        random_number()?
    ));
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    if permissions.is_some() {
        // Never more open than the target, not even before its mode is copied.
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    completed(Operation::CreateTemporary, &temporary);
    let written = (|| {
        if let Some(permissions) = permissions {
            file.set_permissions(permissions)?;
        }
        file.write_all(contents)?;
        completed(Operation::Write, &temporary);
        sync_to_disk(&file)?;
        completed(Operation::SyncFile, &temporary);
        fs::rename(&temporary, path)?;
        completed(Operation::Rename, path);
        Ok(())
    })();
    if written.is_err() {
        // The first error is the one to report; a leftover is removed by a later write.
        let _ = fs::remove_file(&temporary);
        return written;
    }
    if sync_directory {
        sync_to_disk(&File::open(directory)?)?;
        completed(Operation::SyncDirectory, directory);
    }
    Ok(())
}

/// Appends one line to a `.jsonl` file with a single write call. A line cut off by a killed
/// writer is closed first, so that it does not swallow the new one.
pub fn append_line(path: &Path, line: &str, sync: bool) -> io::Result<()> {
    if line.contains('\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a line must not contain a line break",
        ));
    }
    let mut file = OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .open(path)?;
    let mut last = *b"\n";
    let mut length = file.metadata()?.len();
    let mut grown = Instant::now();
    while length > 0 {
        file.seek(SeekFrom::Start(length - 1))?;
        file.read_exact(&mut last)?;
        if last == *b"\n" || grown.elapsed() >= CUT_OFF_AFTER {
            break;
        }
        // Another writer may be in the middle of its line: a cut off one stops growing.
        // Real time even under the fake clock, because this depends on another process.
        std::thread::sleep(Duration::from_millis(1));
        let now = file.metadata()?.len();
        if now != length {
            length = now;
            grown = Instant::now();
        }
    }
    let lead = if last == *b"\n" { "" } else { "\n" };
    let bytes = format!("{lead}{line}\n").into_bytes();
    // Not `write_all`: a second call could interleave with another writer.
    if file.write(&bytes)? != bytes.len() {
        return Err(io::Error::new(
            io::ErrorKind::WriteZero,
            "the line was only partly written",
        ));
    }
    completed(Operation::Append, path);
    if sync {
        sync_to_disk(&file)?;
        completed(Operation::SyncFile, path);
    }
    Ok(())
}

/// Plain `fsync`. `File::sync_all` is `F_FULLFSYNC` on macOS, which is too costly (FR-ARC-007).
fn sync_to_disk(file: &File) -> io::Result<()> {
    Ok(rustix::fs::fsync(file)?)
}

/// Best effort: a leftover that cannot be removed does not fail the write.
fn remove_stale_temporaries(directory: &Path) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let now = clock::file_age_now();
    for entry in entries.flatten() {
        let name = entry.file_name();
        let stale = name
            .as_encoded_bytes()
            .starts_with(TEMPORARY_PREFIX.as_bytes())
            && entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|modified| {
                    now.duration_since(modified)
                        .is_ok_and(|age| age > TEMPORARY_LIFETIME)
                });
        if stale {
            let _ = fs::remove_file(entry.path());
        }
    }
}

fn random_number() -> io::Result<u64> {
    let mut bytes = [0; 8];
    File::open("/dev/urandom")?.read_exact(&mut bytes)?;
    Ok(u64::from_ne_bytes(bytes))
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;
    use std::time::SystemTime;

    use super::*;

    fn mode(path: &Path) -> io::Result<u32> {
        Ok(fs::metadata(path)?.permissions().mode() & 0o7777)
    }

    fn names(directory: &Path) -> io::Result<Vec<String>> {
        let mut names = fs::read_dir(directory)?
            .map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()))
            .collect::<io::Result<Vec<_>>>()?;
        names.sort();
        Ok(names)
    }

    // req: FR-QAS-025 AC 3
    #[test]
    fn keeps_the_mode_of_an_existing_file() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("project.json");
        for wanted in [0o640, 0o600, 0o664] {
            fs::write(&file, "old")?;
            fs::set_permissions(&file, fs::Permissions::from_mode(wanted))?;

            write_atomic(&file, b"new", true)?;

            assert_eq!(mode(&file)?, wanted);
            assert_eq!(fs::read(&file)?, b"new");
        }
        assert_eq!(names(folder.path())?, ["project.json"]);
        Ok(())
    }

    // req: FR-QAS-025 AC 3
    #[test]
    fn creates_folders_private_and_leaves_existing_modes_alone() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        fs::set_permissions(folder.path(), fs::Permissions::from_mode(0o750))?;
        let home = folder.path().join("home");

        create_directory(&home.join("projects/web"))?;
        create_directory(folder.path())?;

        assert_eq!(mode(&home)?, 0o700);
        assert_eq!(mode(&home.join("projects/web"))?, 0o700);
        assert_eq!(mode(folder.path())?, 0o750);
        Ok(())
    }

    #[cfg(debug_assertions)]
    #[test]
    fn syncs_the_temporary_file_before_the_rename_and_the_folder_after_it() -> io::Result<()> {
        use crate::Operation::*;
        use crate::test_interface::record;

        let folder = tempfile::tempdir()?;
        let file = folder.path().join("task.json");

        let (result, steps) = record(|| write_atomic(&file, b"{}", true));
        result?;

        let operations: Vec<_> = steps.iter().map(|step| step.operation).collect();
        assert_eq!(
            operations,
            [CreateTemporary, Write, SyncFile, Rename, SyncDirectory]
        );
        assert_eq!(steps[2].path, steps[0].path);
        assert_eq!(steps[3].path, file);
        assert_eq!(steps[4].path, folder.path());

        let (result, steps) = record(|| write_atomic(&file, b"{}", false));
        result?;
        assert_eq!(steps.last().map(|step| step.operation), Some(Rename));

        let ledger = folder.path().join("ledger.jsonl");
        let (result, steps) = record(|| append_line(&ledger, "{}", true));
        result?;
        let operations: Vec<_> = steps.iter().map(|step| step.operation).collect();
        assert_eq!(operations, [Append, SyncFile]);
        Ok(())
    }

    #[test]
    fn leaves_no_temporary_file_when_the_write_fails() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let target = folder.path().join("taken");
        fs::create_dir(&target)?;

        assert!(write_atomic(&target, b"new", false).is_err());

        assert_eq!(names(folder.path())?, ["taken"]);
        Ok(())
    }

    #[test]
    fn removes_temporary_files_older_than_an_hour() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        for (name, age) in [(".tmp-1-old", 3660), (".tmp-1-new", 60), ("old.json", 3660)] {
            File::create(folder.path().join(name))?
                .set_modified(SystemTime::now() - Duration::from_secs(age))?;
        }

        write_atomic(&folder.path().join("task.json"), b"{}", false)?;

        assert_eq!(
            names(folder.path())?,
            [".tmp-1-new", "old.json", "task.json"]
        );
        Ok(())
    }

    #[test]
    fn concurrent_appends_add_no_empty_lines() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("events.jsonl");
        // Longer than a memory page, so that a reader can see a write half done.
        let line = "x".repeat(9000);

        std::thread::scope(|scope| {
            let writers: Vec<_> = (0..8)
                .map(|_| {
                    scope.spawn(|| (0..200).try_for_each(|_| append_line(&file, &line, false)))
                })
                .collect();
            writers
                .into_iter()
                .try_for_each(|writer| writer.join().unwrap())
        })?;

        let written = fs::read_to_string(&file)?;
        assert_eq!(written.lines().filter(|found| *found != line).count(), 0);
        assert_eq!(written.lines().count(), 1600);
        Ok(())
    }

    #[cfg(debug_assertions)]
    #[test]
    fn counts_every_created_folder() -> io::Result<()> {
        let folder = tempfile::tempdir()?;

        let (result, steps) =
            crate::test_interface::record(|| create_directory(&folder.path().join("a/b/c")));
        result?;

        let created: Vec<_> = steps.iter().map(|step| step.path.clone()).collect();
        let expected = ["a", "a/b", "a/b/c"].map(|name| folder.path().join(name));
        assert_eq!(created, expected);
        fs::write(folder.path().join("file"), "")?;
        assert!(create_directory(&folder.path().join("file")).is_err());
        Ok(())
    }

    // req: FR-ARC-007 AC 5
    #[test]
    fn closes_a_cut_off_line_before_appending() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("history.jsonl");

        append_line(&file, "{\"a\":1}", false)?;
        OpenOptions::new()
            .append(true)
            .open(&file)?
            .write_all(b"{\"cut")?;
        append_line(&file, "{\"b\":2}", false)?;
        append_line(&file, "{\"c\":3}", false)?;

        assert_eq!(
            fs::read_to_string(&file)?,
            "{\"a\":1}\n{\"cut\n{\"b\":2}\n{\"c\":3}\n"
        );
        assert!(append_line(&file, "a\nb", false).is_err());
        Ok(())
    }
}
