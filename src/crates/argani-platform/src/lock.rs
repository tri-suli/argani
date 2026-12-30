//! The only API for the lock files of the Argani home: exclusive advisory locks bound to one
//! open file description, released when it is closed or its process ends.

use std::cell::RefCell;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::{Operation, completed, file, system};

pub const WAIT_LIMIT: Duration = Duration::from_secs(10);
const RETRY_INTERVAL: Duration = Duration::from_millis(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Lock {
    Registry,
    Project {
        project: String,
    },
    Task {
        project: String,
        number: u64,
    },
    Bin,
    Improvement,
    Office,
    /// Held by `office serve` for its whole life.
    OfficeServer,
    /// Held while one long action runs.
    Work {
        project: String,
        number: u64,
        action: String,
    },
}

/// Position of a lock in the fixed order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Level {
    /// Taken in rising rank: task, project, registry.
    Tiered(u8),
    /// Nothing tiered and no other leaf is taken while one is held.
    Leaf,
    /// Only tried, never waited for, and outside the order.
    Marker,
}

impl Lock {
    fn level(&self) -> Level {
        match self {
            Lock::Task { .. } => Level::Tiered(1),
            Lock::Project { .. } => Level::Tiered(2),
            Lock::Registry => Level::Tiered(3),
            Lock::Bin | Lock::Improvement | Lock::Office => Level::Leaf,
            Lock::OfficeServer | Lock::Work { .. } => Level::Marker,
        }
    }

    /// Where the lock file is inside the Argani home.
    pub fn path(&self, home: &Path) -> io::Result<PathBuf> {
        let name = |text: &str| {
            if text.is_empty() || text.starts_with('.') || text.contains(['/', '\0']) {
                Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("`{text}` cannot be part of a lock file name"),
                ))
            } else {
                Ok(text.to_owned())
            }
        };
        let relative = match self {
            Lock::Registry => "registry.lock".to_owned(),
            Lock::Project { project } => format!("projects/{}.lock", name(project)?),
            Lock::Task { project, number } => format!("tasks/{}/{number}.lock", name(project)?),
            Lock::Bin => "bin.lock".to_owned(),
            Lock::Improvement => "improvement.lock".to_owned(),
            Lock::Office => "office.lock".to_owned(),
            Lock::OfficeServer => "office-server.lock".to_owned(),
            Lock::Work {
                project,
                number,
                action,
            } => format!("work/{}-{number}-{}.lock", name(project)?, name(action)?),
        };
        Ok(home.join("locks").join(relative))
    }
}

/// Written into the lock file for error messages. It never decides who holds the lock.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Holder {
    pub pid: u32,
    pub action: String,
    pub task: Option<String>,
    pub session: Option<String>,
    pub since: String,
}

#[derive(Debug)]
pub enum LockError {
    /// Another holder did not release the lock within the wait limit.
    Timeout {
        lock: Lock,
        holder: Option<Box<Holder>>,
    },
    /// A bug in the caller: the request breaks the lock order. Nothing was waited for.
    Order {
        lock: Lock,
    },
    Io {
        path: PathBuf,
        source: io::Error,
    },
}

/// The locks of one action run; the order is enforced across everything it holds.
pub struct ActionLocks {
    home: PathBuf,
    wait_limit: Duration,
    held: RefCell<Vec<Level>>,
}

/// A held lock; dropping it releases the lock.
pub struct LockGuard<'run> {
    lock: Lock,
    file: File,
    level: Level,
    held: &'run RefCell<Vec<Level>>,
}

impl LockGuard<'_> {
    /// Which lock is held, so that a writer can check that it is the one it needs.
    pub fn lock(&self) -> &Lock {
        &self.lock
    }
}

impl Drop for LockGuard<'_> {
    fn drop(&mut self) {
        // Closing releases too, but a child being started elsewhere can keep the descriptor
        // open until its exec. On failure the close still releases.
        let _ = self.file.unlock();
        #[cfg(debug_assertions)]
        crate::test_interface::accessed("unlock", &format!("{:?}", self.lock), None);
        let mut held = self.held.borrow_mut();
        if let Some(index) = held.iter().position(|level| *level == self.level) {
            held.remove(index);
        }
    }
}

impl ActionLocks {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self {
            home: home.into(),
            wait_limit: WAIT_LIMIT,
            held: RefCell::new(Vec::new()),
        }
    }

    #[cfg(debug_assertions)]
    pub fn with_wait_limit(mut self, wait_limit: Duration) -> Self {
        self.wait_limit = wait_limit;
        self
    }

    /// Takes a tiered or leaf lock, waiting at most the wait limit.
    pub fn acquire(&self, lock: &Lock, holder: &Holder) -> Result<LockGuard<'_>, LockError> {
        if lock.level() == Level::Marker {
            return Err(LockError::Order { lock: lock.clone() });
        }
        let (file, path) = self.open(lock)?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => {
                    #[cfg(debug_assertions)]
                    crate::test_interface::waited(lock, start.elapsed());
                    return self.hold(file, &path, lock, holder);
                }
                Err(TryLockError::WouldBlock) => {}
                Err(TryLockError::Error(source)) => return Err(LockError::Io { path, source }),
            }
            let left = self.wait_limit.saturating_sub(start.elapsed());
            if left.is_zero() {
                #[cfg(debug_assertions)]
                crate::test_interface::waited(lock, start.elapsed());
                return Err(LockError::Timeout {
                    lock: lock.clone(),
                    holder: read_holder(&path).map(Box::new),
                });
            }
            // Real time even under the fake clock: the wait depends on another process.
            std::thread::sleep(left.min(RETRY_INTERVAL));
        }
    }

    /// Takes the lock only if it is free right now; `None` if it is held.
    pub fn try_acquire(
        &self,
        lock: &Lock,
        holder: &Holder,
    ) -> Result<Option<LockGuard<'_>>, LockError> {
        let (file, path) = self.open(lock)?;
        match file.try_lock() {
            Ok(()) => self.hold(file, &path, lock, holder).map(Some),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(source)) => Err(LockError::Io { path, source }),
        }
    }

    /// Checks the order, then opens a new file description. std opens it close-on-exec.
    fn open(&self, lock: &Lock) -> Result<(File, PathBuf), LockError> {
        #[cfg(debug_assertions)]
        crate::test_interface::accessed("lock-open", &format!("{lock:?}"), None);
        let level = lock.level();
        let allowed = match level {
            Level::Marker => true,
            Level::Leaf => !self.held.borrow().contains(&Level::Leaf),
            Level::Tiered(rank) => self
                .held
                .borrow()
                .iter()
                .all(|held| matches!(held, Level::Tiered(other) if *other < rank)),
        };
        if !allowed {
            return Err(LockError::Order { lock: lock.clone() });
        }
        let path = lock.path(&self.home).map_err(|source| LockError::Io {
            path: self.home.join("locks"),
            source,
        })?;
        let opened = path
            .parent()
            .map_or(Ok(()), file::create_directory)
            .and_then(|()| {
                // The file is never removed or renamed: that would split the lock in two.
                let mut options = OpenOptions::new();
                options.read(true).write(true).create(true).truncate(false);
                system::private_file(&mut options);
                options.open(&path)
            });
        match opened {
            Ok(file) => Ok((file, path)),
            Err(source) => Err(LockError::Io { path, source }),
        }
    }

    /// Writes the holder in place: a rename would give the next opener another file to lock.
    fn hold(
        &self,
        mut file: File,
        path: &Path,
        lock: &Lock,
        holder: &Holder,
    ) -> Result<LockGuard<'_>, LockError> {
        serde_json::to_vec(holder)
            .map_err(io::Error::from)
            .and_then(|text| {
                file.set_len(0)?;
                file.write_all(&text)
            })
            .map_err(|source| LockError::Io {
                path: path.to_owned(),
                source,
            })?;
        completed(Operation::Write, path);
        #[cfg(debug_assertions)]
        crate::test_interface::accessed("lock", &format!("{lock:?}"), Some(&holder.action));
        let level = lock.level();
        if level != Level::Marker {
            self.held.borrow_mut().push(level);
        }
        Ok(LockGuard {
            lock: lock.clone(),
            file,
            level,
            held: &self.held,
        })
    }
}

/// Reads twice, because the holder may be rewriting the file in place.
fn read_holder(path: &Path) -> Option<Holder> {
    let first = fs::read(path).ok()?;
    let second = fs::read(path).ok()?;
    (first == second)
        .then(|| serde_json::from_slice(&first).ok())
        .flatten()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn holder() -> Holder {
        Holder {
            pid: std::process::id(),
            action: "task sync".to_owned(),
            task: Some("WEB-12".to_owned()),
            session: None,
            since: "2026-12-12T09:30:00.000Z".to_owned(),
        }
    }

    fn task(number: u64) -> Lock {
        Lock::Task {
            project: "web".to_owned(),
            number,
        }
    }

    fn project(name: &str) -> Lock {
        Lock::Project {
            project: name.to_owned(),
        }
    }

    fn refused(locks: &ActionLocks, lock: &Lock) -> bool {
        matches!(locks.acquire(lock, &holder()), Err(LockError::Order { .. }))
            && matches!(
                locks.try_acquire(lock, &holder()),
                Err(LockError::Order { .. })
            )
    }

    #[test]
    fn puts_every_lock_file_in_the_locks_folder_with_private_modes() -> io::Result<()> {
        let folder = tempfile::tempdir()?;
        let home = folder.path().join("home");
        let work = Lock::Work {
            project: "web".to_owned(),
            number: 12,
            action: "run-acceptance".to_owned(),
        };
        let expected = [
            (task(12), "locks/tasks/web/12.lock"),
            (project("web"), "locks/projects/web.lock"),
            (Lock::Registry, "locks/registry.lock"),
            (Lock::Bin, "locks/bin.lock"),
            (Lock::Improvement, "locks/improvement.lock"),
            (Lock::Office, "locks/office.lock"),
            (Lock::OfficeServer, "locks/office-server.lock"),
            (work, "locks/work/web-12-run-acceptance.lock"),
        ];
        for (lock, path) in expected {
            let locks = ActionLocks::new(&home);

            let guard = locks.try_acquire(&lock, &holder());

            assert!(matches!(guard, Ok(Some(_))), "{path}");
            let file = home.join(path);
            assert_eq!(fs::metadata(&file)?.permissions().mode() & 0o777, 0o600);
            for parent in file
                .ancestors()
                .skip(1)
                .take_while(|p| p.starts_with(&home))
            {
                assert_eq!(fs::metadata(parent)?.permissions().mode() & 0o777, 0o700);
            }
            assert_eq!(read_holder(&file), Some(holder()));
        }
        Ok(())
    }

    // req: FR-ARC-007 AC 2
    #[test]
    fn refuses_tiered_locks_out_of_order_without_waiting() -> Result<(), LockError> {
        let folder = tempfile::tempdir().map_err(|source| LockError::Io {
            path: PathBuf::new(),
            source,
        })?;
        let locks = ActionLocks::new(folder.path());

        let held_task = locks.acquire(&task(1), &holder())?;
        let held_project = locks.acquire(&project("web"), &holder())?;
        assert!(refused(&locks, &task(2)));
        assert!(refused(&locks, &project("other")));
        let held_registry = locks.acquire(&Lock::Registry, &holder())?;
        drop(held_project);
        assert!(refused(&locks, &project("web")));
        assert!(refused(&locks, &task(2)));

        drop(held_registry);
        drop(held_task);
        let held_project = locks.acquire(&project("web"), &holder())?;
        assert!(refused(&locks, &task(1)));
        drop(held_project);
        let _registry = locks.acquire(&Lock::Registry, &holder())?;
        assert!(refused(&locks, &project("web")));
        Ok(())
    }

    // req: FR-ARC-007 AC 4
    #[test]
    fn takes_only_marker_locks_while_a_leaf_is_held() -> Result<(), LockError> {
        let folder = tempfile::tempdir().map_err(|source| LockError::Io {
            path: PathBuf::new(),
            source,
        })?;
        let locks = ActionLocks::new(folder.path());

        let _task = locks.acquire(&task(1), &holder())?;
        let _leaf = locks.acquire(&Lock::Improvement, &holder())?;
        for lock in [project("web"), Lock::Registry, Lock::Bin, Lock::Office] {
            assert!(refused(&locks, &lock), "{lock:?}");
        }

        let marker = locks.try_acquire(&Lock::OfficeServer, &holder())?;
        assert!(marker.is_some());
        assert!(locks.try_acquire(&Lock::OfficeServer, &holder())?.is_none());
        assert!(matches!(
            locks.acquire(&Lock::OfficeServer, &holder()),
            Err(LockError::Order { .. })
        ));
        Ok(())
    }

    #[test]
    fn rejects_a_name_that_leaves_the_locks_folder() {
        let locks = ActionLocks::new("/nonexistent");

        for name in ["", "..", "a/b"] {
            assert!(matches!(
                locks.acquire(&project(name), &holder()),
                Err(LockError::Io { .. })
            ));
        }
    }
}
