//! What the lock files promise, shown with real processes. The helper processes are this test
//! executable run again. These tests measure real time (FR-QAS-010 exempts them).

use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};

use argani_platform::lock::{ActionLocks, Holder, Lock};

const ROLE: &str = "LOCK_CONTRACT_ROLE";
const HOME: &str = "LOCK_CONTRACT_HOME";
const READY: &str = "lock-contract-ready";

fn holder() -> Holder {
    Holder {
        pid: std::process::id(),
        action: "task sync".to_owned(),
        task: Some("WEB-12".to_owned()),
        session: None,
        since: "2026-12-12T09:30:00.000Z".to_owned(),
    }
}

fn task() -> Lock {
    Lock::Task {
        project: "web".to_owned(),
        number: 12,
    }
}

fn helper(role: &str, home: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "helper_process", "--nocapture"])
        .env(ROLE, role)
        .env(HOME, home);
    command
}

/// Waits until a helper printed the ready marker.
fn wait_until_ready(child: &mut Child) {
    let output = BufReader::new(child.stdout.take().unwrap());
    let ready = output.lines().any(|line| line.unwrap().contains(READY));
    assert!(ready, "the helper ended before it was ready");
}

/// A process that holds the task lock until it is killed. Its input stays open as long as the
/// returned pipe, which also ends a grandchild that waits on it.
fn start_holder(role: &str, home: &Path) -> (Child, ChildStdin) {
    let mut child = helper(role, home)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let input = child.stdin.take().unwrap();
    wait_until_ready(&mut child);
    (child, input)
}

/// Not a test of its own: the body of the helper processes.
#[test]
fn helper_process() {
    let Ok(role) = std::env::var(ROLE) else {
        return;
    };
    let wait_for_end_of_input = || std::io::stdin().lines().for_each(drop);
    if role == "bystander" {
        println!("\n{READY}");
        wait_for_end_of_input();
        return;
    }
    let locks = ActionLocks::new(std::env::var_os(HOME).unwrap());
    let _guard = locks.acquire(&task(), &holder()).unwrap();
    if role == "holder-with-child" {
        // The child inherits the input pipe and outlives this process.
        let mut child = helper("bystander", Path::new(""))
            .stdout(Stdio::piped())
            // Its report at the end goes to the pipe nobody reads any more.
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait_until_ready(&mut child);
    }
    println!("\n{READY}");
    wait_for_end_of_input();
}

fn kill_and_take_over(mut child: Child, home: &Path) {
    let locks = ActionLocks::new(home);
    assert!(locks.try_acquire(&task(), &holder()).unwrap().is_none());
    let start = Instant::now();
    child.kill().unwrap();
    let guard = locks.acquire(&task(), &holder());
    assert!(start.elapsed() <= Duration::from_millis(100));
    assert!(guard.is_ok());
    child.wait().unwrap();
}

// req: FR-ARC-006 AC 1, FR-QAS-031 AC 1
#[test]
fn a_killed_holder_frees_the_lock_within_100_milliseconds() {
    let home = tempfile::tempdir().unwrap();
    let (child, _input) = start_holder("holder", home.path());

    kill_and_take_over(child, home.path());
}

// req: FR-ARC-006 AC 5
#[test]
fn a_child_of_the_holder_does_not_inherit_the_lock() {
    let home = tempfile::tempdir().unwrap();
    // The input pipe is still open while taking over, so the grandchild is still alive.
    let (child, _input) = start_holder("holder-with-child", home.path());

    kill_and_take_over(child, home.path());
}

// req: FR-ARC-006 AC 6
#[cfg(debug_assertions)]
#[test]
fn two_descriptions_in_one_process_exclude_each_other() {
    let home = tempfile::tempdir().unwrap();
    let limit = Duration::from_millis(200);
    let first = ActionLocks::new(home.path());
    let second = ActionLocks::new(home.path()).with_wait_limit(limit);
    let held = first.acquire(&task(), &holder()).unwrap();

    assert!(second.try_acquire(&task(), &holder()).unwrap().is_none());
    let start = Instant::now();
    let refused = second.acquire(&task(), &holder());

    let waited = start.elapsed();
    assert!(
        waited >= limit && waited <= limit + Duration::from_millis(50),
        "waited {waited:?} for a limit of {limit:?}"
    );
    assert!(matches!(
        refused,
        Err(argani_platform::lock::LockError::Timeout { holder: Some(found), .. }) if *found == holder()
    ));
    drop(held);
    assert!(second.acquire(&task(), &holder()).is_ok());
}

#[test]
fn a_waiting_request_gets_the_lock_once_it_is_released() {
    let home = tempfile::tempdir().unwrap();
    let locks = ActionLocks::new(home.path());
    let held = locks.acquire(&task(), &holder()).unwrap();
    std::thread::scope(|scope| {
        let waiting = scope.spawn(|| {
            ActionLocks::new(home.path())
                .acquire(&task(), &holder())
                .is_ok()
        });
        std::thread::sleep(Duration::from_millis(50));
        assert!(!waiting.is_finished());
        drop(held);
        assert!(waiting.join().unwrap());
    });
}

// req: FR-ARC-007 AC 6
#[test]
fn writing_the_holder_keeps_the_file_and_the_lock() {
    let home = tempfile::tempdir().unwrap();
    let file = home.path().join("locks/tasks/web/12.lock");
    // A first holder leaves the file behind.
    drop(
        ActionLocks::new(home.path())
            .acquire(&task(), &holder())
            .unwrap(),
    );
    let inode = fs::metadata(&file).unwrap().ino();

    let (mut child, _input) = start_holder("holder", home.path());

    assert_eq!(fs::metadata(&file).unwrap().ino(), inode);
    let written: Holder = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
    assert_eq!(written.pid, child.id());
    let beside: Vec<_> = fs::read_dir(file.parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(beside, ["12.lock"]);
    let locks = ActionLocks::new(home.path());
    assert!(locks.try_acquire(&task(), &holder()).unwrap().is_none());
    child.kill().unwrap();
    child.wait().unwrap();
}
