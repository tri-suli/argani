//! Many processes on one Argani home (FR-QAS-011, NFR-BRD-003, NFR-ARC-002): action processes,
//! which are this test executable run again, and the hooks of the binary beside them. These
//! tests run real processes on the real clock (FR-QAS-010 exempts them).
//!
//! `task sync`, `task command`, `task create-snapshot`, `factory split`, and `factory
//! time-limit` run as the binary. Creating a task, claiming it, recording an agent run, and
//! writing an event call the core, because the binary has no subcommand for them yet. Not
//! covered yet: `office serve`, answers of the office, and the other factory steps.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant, SystemTime};

use argani_core::events::{Envelope, Source};
use argani_core::factory::StartRequest;
use argani_core::home::{
    self, ArganiHome, ClaimAction, Event, FoundTask, History, NewLink, NewTask, Step,
};
use argani_core::{index, ledger};
use argani_platform::lock::{ActionLocks, Holder, Lock, LockError, WAIT_LIMIT};
use argani_platform::test_interface::longest_lock_wait;
use serde_json::{Map, Value, json};

/// Where the recorder of the platform writes, below the root.
const ACCESS_LOG: &str = "access.jsonl";
const PROCESSES: usize = 8;
const ROOT: &str = "CONCURRENCY_ROOT";
const PROCESS: &str = "CONCURRENCY_PROCESS";
const ACTIONS: &str = "CONCURRENCY_ACTIONS";
const HOOK_SESSIONS: [&str; 4] = ["s1", "s2", "s3", "s4"];
/// The tasks that every process works on, one for each hook session.
const SHARED: [&str; 4] = ["WEB-1", "WEB-2", "API-1", "API-2"];
/// What a process does in turn: the numbers are the arms of `Worker::act`. Creating, answering,
/// and cancelling a task write the most, so they come up once each.
const MIX: [u8; 16] = [0, 3, 4, 6, 1, 3, 5, 4, 2, 3, 5, 6, 3, 4, 5, 6];
/// A lock that is still not free after this long is a deadlock.
const DEADLOCK: Duration = Duration::from_secs(300);
const APPROVED_INTENT: &str = include_str!("../fixtures/intent/valid-approved-by-human.md");
const QUESTIONS: &str = include_str!("../fixtures/intent/valid-three-questions.md");

fn home_of(root: &Path) -> ArganiHome {
    ArganiHome::locate(Some(root.join("home").as_os_str()), None).unwrap()
}

fn locks(home: &ArganiHome) -> ActionLocks {
    ActionLocks::new(home.root())
}

/// Repeats a call of the core whose lock was not free within the wait limit of the product.
fn patiently<T>(mut call: impl FnMut() -> Result<T, home::Error>) -> T {
    let start = Instant::now();
    loop {
        match call() {
            Err(home::Error::Lock(LockError::Timeout { .. })) if start.elapsed() < DEADLOCK => {}
            result => return result.unwrap(),
        }
    }
}

/// The binary on the home below `root`.
fn argani(root: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_argani"));
    command
        .args(arguments)
        .env("ARGANI_HOME", root.join("home"))
        .env("HOME", root)
        .env("ARGANI_TEST_ACCESS_LOG", root.join(ACCESS_LOG))
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    command
}

fn output_of(mut command: Command, input: &str) -> Output {
    let mut child = command.spawn().unwrap();
    // A call that reads nothing may be gone already.
    let _ = child.stdin.take().unwrap().write_all(input.as_bytes());
    child.wait_with_output().unwrap()
}

fn holder() -> Holder {
    Holder {
        pid: std::process::id(),
        action: "concurrency test".to_owned(),
        task: None,
        session: None,
        since: "2026-12-12T09:30:00.000Z".to_owned(),
    }
}

fn create_task(home: &ArganiHome, locks: &ActionLocks, project: &str, request: &str) -> FoundTask {
    let root = home.project(project).unwrap().paths[0].clone();
    let holder = holder();
    let tasks = patiently(|| home.lock_tasks(locks, &holder, project));
    let new = NewTask {
        request,
        working_directory: &root,
        project_root: &root,
        link: NewLink::None,
    };
    tasks.prepare(&new).unwrap().publish().unwrap().0
}

/// One action process: what it did is left in a file for the checks.
struct Worker<'a> {
    root: &'a Path,
    home: &'a ArganiHome,
    locks: &'a ActionLocks,
    holder: Holder,
    number: usize,
    done: Vec<Value>,
}

impl Worker<'_> {
    fn note(&mut self, kind: &str, task: &str, value: impl Into<Value>) {
        self.done
            .push(json!({"kind": kind, "task": task, "value": value.into()}));
    }

    /// The exit code and the answer of one call of the binary. Success and a refusal of the
    /// product are the outcomes; a broken file is not one.
    fn call(&mut self, arguments: &[&str], input: &str) -> (i32, Value) {
        let output = output_of(argani(self.root, arguments), input);
        let code = output.status.code();
        assert!(matches!(code, Some(0 | 1)), "{arguments:?}: {output:?}");
        let answer: Value = serde_json::from_slice(&output.stdout).unwrap();
        if answer["messages"][0]["key"] == "lock-timeout" {
            self.note("lock-timeout", "", Value::Null);
        }
        (code.unwrap(), answer)
    }

    /// A call on a task that no other process works on: the one refusal left is a lock that
    /// was not free within its wait limit (NFR-ARC-002). `true` when the action was done.
    fn own(&mut self, arguments: &[&str], input: &str) -> bool {
        let (code, answer) = self.call(arguments, input);
        let key = &answer["messages"][0]["key"];
        assert!(
            code == 0 || key == "lock-timeout",
            "{arguments:?}: {answer}"
        );
        code == 0
    }

    fn command(&mut self, text: &str) -> bool {
        self.own(&["task", "command", "--from-skill"], text)
    }

    /// Claims a shared task, records one agent run in it, and releases it. Two orchestrator
    /// sessions want every task: one has the CLI session of its hooks, one another.
    fn run_agent(&mut self, step: usize) {
        let which = (self.number + step) % SHARED.len();
        let task = self.home.find_task(SHARED[which], None).unwrap();
        let lock = Lock::Task {
            project: task.project.clone(),
            number: task.code.number,
        };
        let kind = if self.number % 2 == 0 { "s" } else { "o" };
        let request = StartRequest {
            agent_session: Some(format!("{kind}{}", which + 1)),
            project_dir: None,
            takeover: step % 7 == 0,
        };
        let code = SHARED[which];
        // Each call takes the task lock anew, so that the other session gets between them.
        let (locks, holder) = (self.locks, self.holder.clone());
        let take = || patiently(|| Ok(locks.acquire(&lock, &holder)?));
        let guard = take();
        let claim = self.home.task_claim(&task, &guard);
        let session = match claim.start(SystemTime::now(), &request) {
            Ok(started) => started.claim.session,
            Err(home::Error::TaskBusy { .. }) => return,
            Err(error) => panic!("{error:?}"),
        };
        drop(guard);
        self.note("claimed", code, session.clone());
        let guard = take();
        let claim = self.home.task_claim(&task, &guard);
        let run = Step {
            role: "builder".to_owned(),
            agent: "argani:builder".to_owned(),
            scope: Some(format!("process {} step {step}", self.number)),
            stage: "needs-build".to_owned(),
            revision: 1,
            ..Step::default()
        };
        let lost = |error| match error {
            home::Error::TaskTakenOver { .. }
            | home::Error::TaskBusy { .. }
            | home::Error::TaskNotClaimed { .. } => {}
            error => panic!("{error:?}"),
        };
        let run = match claim.start_run(SystemTime::now(), &session, run, None, Vec::new()) {
            Ok(returned) => returned.run,
            Err(error) => return lost(error),
        };
        drop(guard);
        let guard = take();
        let claim = self.home.task_claim(&task, &guard);
        match claim.report_run(SystemTime::now(), &session, run, false) {
            Ok(_) => self.note("ran", code, run),
            Err(error) => return lost(error),
        }
        match claim.release(SystemTime::now(), &session) {
            Ok(()) => self.note("released", code, session),
            Err(error) => lost(error),
        }
    }

    fn act(&mut self, step: usize) {
        let project = if step % 2 == 0 { "web" } else { "api" };
        let shared = SHARED[(self.number + step / MIX.len()) % SHARED.len()];
        let request = format!("Process {} step {step}", self.number);
        let session = "0".repeat(32);
        match MIX[step % MIX.len()] {
            0 => {
                let task = create_task(self.home, self.locks, project, &request);
                let code = task.code.to_string();
                self.note("created", &code, Value::Null);
                // Takes the lock of the task and then that of the project. Not every time:
                // each split adds a task, and the run gets slower with each one.
                if step % 64 == 0 {
                    let input = json!({"parts": [{"index": 2, "description": request,
                        "reason": "separate-deliverables", "after": ["origin"]}]});
                    let split = ["factory", "split", &code, "--session", &session];
                    let (exit, answer) = self.call(&split, &input.to_string());
                    if exit == 0 {
                        for part in answer["data"]["tasks"].as_array().unwrap() {
                            self.note("created", part["code"].as_str().unwrap(), Value::Null);
                        }
                        self.note("split", &code, Value::Null);
                    } else {
                        assert_eq!(answer["messages"][0]["key"], "lock-timeout", "{answer}");
                    }
                }
            }
            // A question of an agent, its Needs human entry, and the answer of the human.
            1 => {
                let task = create_task(self.home, self.locks, project, &request);
                let code = task.code.to_string();
                self.note("created", &code, Value::Null);
                fs::write(task.folder.join("intent.md"), QUESTIONS).unwrap();
                if self.own(&["task", "sync", &code], "")
                    && self.command(&format!(
                        "answer {code} Q1: 1 Q2: \"Thank you\" Q3: Indonesian"
                    ))
                {
                    self.note("answered", &code, Value::Null);
                }
            }
            // Takes the task and project locks, and writes the ledger and the index.
            2 => {
                let task = create_task(self.home, self.locks, project, &request);
                let code = task.code.to_string();
                self.note("created", &code, Value::Null);
                if self.command(&format!("cancel {code} not needed")) {
                    self.note("cancelled", &code, Value::Null);
                }
            }
            3 => self.run_agent(step),
            // Both are refused while another session holds the task, or when the column of
            // the task does not allow them.
            4 => {
                let limit = if step % 2 == 0 { "45m" } else { "1h" };
                let input = json!({"limit": limit, "reason": request});
                let change = ["factory", "time-limit", shared, "--session", &session];
                if self.call(&change, &input.to_string()).0 == 0 {
                    self.note("limited", shared, Value::Null);
                }
            }
            // A long action, whose work runs without the task lock.
            5 => {
                let create = ["task", "create-snapshot", shared, "--session", &session];
                if self.call(&create, "").0 == 0 {
                    self.note("copied", shared, Value::Null);
                }
            }
            _ => {
                let envelope = Envelope {
                    event: "concurrency-test",
                    source: Source::Binary,
                    session: None,
                    project: Some(project),
                    task: None,
                };
                // Longer than one page, so that a line written in parts would show.
                let mut fields = Map::new();
                fields.insert("text".to_owned(), request.repeat(300).into());
                let written = self.home.write_event(SystemTime::now(), &envelope, fields);
                assert!(written.unwrap());
                self.note("event", "", Value::Null);
            }
        }
    }
}

/// Not a test of its own: the body of the action processes.
#[test]
fn action_process() {
    let Some(root) = std::env::var_os(ROOT).map(PathBuf::from) else {
        return;
    };
    let number: usize = std::env::var(PROCESS).unwrap().parse().unwrap();
    let actions: usize = std::env::var(ACTIONS).unwrap().parse().unwrap();
    let home = home_of(&root);
    let locks = locks(&home);
    let mut worker = Worker {
        root: &root,
        home: &home,
        locks: &locks,
        holder: holder(),
        number,
        done: Vec::new(),
    };
    while !root.join("start").exists() {
        std::thread::yield_now();
    }
    for step in 0..actions {
        worker.act(step);
    }
    let done = serde_json::to_vec(&worker.done).unwrap();
    fs::write(root.join(format!("done-{number}.json")), done).unwrap();
}

/// Two agents of each of the four CLI sessions call `after-tool` as often as `events` says.
fn hook_load(root: &Path, events: usize) {
    let hook = |session: &str, event: &str| {
        let input = json!({"session_id": session, "cwd": root.join("web").display().to_string(),
            "agent_type": "argani:builder", "agent_id": "instance-1", "tool_name": "Bash"});
        let output = output_of(argani(root, &["hook", event]), &input.to_string());
        assert!(output.status.success(), "{output:?}");
    };
    std::thread::scope(|scope| {
        for session in HOOK_SESSIONS.iter().chain(&HOOK_SESSIONS) {
            scope.spawn(move || {
                for call in 0..events {
                    hook(session, "after-tool");
                    // Adds lines to the event log beside those of the actions.
                    if call % 10 == 0 {
                        hook(session, "agent-start");
                    }
                }
            });
        }
    });
}

/// Every line of a JSON Lines file, which must be whole and readable.
fn lines(file: &Path) -> Vec<Value> {
    let content = fs::read_to_string(file).unwrap();
    let lines = content.split_inclusive('\n');
    lines
        .map(|line| {
            assert!(line.ends_with('\n'), "{}: {line:?}", file.display());
            serde_json::from_str(line).unwrap_or_else(|_| panic!("{}: {line:?}", file.display()))
        })
        .collect()
}

/// The claim entries of a history never leave two holders.
fn check_holders(task: &str, history: &History) {
    let mut holder: Option<&str> = None;
    for entry in &history.entries {
        let Event::Claim {
            action,
            session,
            previous,
        } = &entry.event
        else {
            continue;
        };
        let ended = previous.as_ref().map(|p| p.previous_session.as_str());
        match action {
            ClaimAction::Acquire => assert_eq!(holder, ended, "{task}: {entry:?}"),
            ClaimAction::Takeover => {
                assert!(holder.is_some() && holder == ended, "{task}: {entry:?}");
            }
            ClaimAction::Release => {
                assert_eq!(holder, Some(session.as_str()), "{task}: {entry:?}");
            }
        }
        holder = (*action != ClaimAction::Release).then_some(session);
    }
}

/// The files that no hook may change.
fn records(home: &ArganiHome, tasks: &[FoundTask]) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    let claims = tasks
        .iter()
        .map(|task| home.claim_file(&task.project, task.code.number));
    let histories = tasks.iter().map(|task| task.folder.join("history.jsonl"));
    claims
        .chain(histories)
        .chain([home.ledger_file(), home.index_file()])
        .map(|file| (file.clone(), fs::read(file).ok()))
        .collect()
}

/// Replays what the recorder saw of every process: a lock is taken only while no lock of the
/// same or a later level is held (the table of FR-ARC-007), in each of the four actions that
/// take two or share the second.
fn check_lock_order(root: &Path) {
    let level = |lock: &str| match lock.split(' ').next() {
        Some("Task") => Some(1),
        Some("Project") => Some(2),
        Some("Registry") => Some(3),
        _ => None,
    };
    let mut held: BTreeMap<u64, Vec<u8>> = BTreeMap::new();
    let mut taken = BTreeSet::new();
    for line in lines(&root.join(ACCESS_LOG)) {
        let Some(level) = level(line["subject"].as_str().unwrap()) else {
            continue;
        };
        let held = held.entry(line["pid"].as_u64().unwrap()).or_default();
        match line["kind"].as_str().unwrap() {
            "lock" => {
                assert!(held.iter().all(|&other| other < level), "{line} {held:?}");
                let action = line["action"].as_str().unwrap().to_owned();
                taken.insert((action, held.last().copied(), level));
                held.push(level);
            }
            "unlock" => held.retain(|&other| other != level),
            _ => {}
        }
    }
    for (action, after) in [
        ("factory split", Some(1)),
        ("task command", Some(1)),
        ("task create-snapshot", Some(1)),
        ("concurrency test", None),
    ] {
        let wanted = (action.to_owned(), after, 2);
        assert!(taken.contains(&wanted), "{wanted:?}: {taken:?}");
    }
}

fn run(actions: usize, events: usize) {
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let home = home_of(&root);
    let locks = locks(&home);
    for (project, prefix) in [("web", "WEB"), ("api", "API")] {
        let directory = root.join(project);
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("main.rs"), "fn main() {}\n").unwrap();
        let settings = Map::from_iter([("verifyCommand".to_owned(), json!("none"))]);
        home.register_project(&locks, &holder(), project, prefix, &directory, settings)
            .unwrap();
        for number in 1..=2 {
            let request = format!("Shared {number}");
            let task = create_task(&home, &locks, project, &request);
            fs::write(task.folder.join("intent.md"), APPROVED_INTENT).unwrap();
        }
    }

    let mut processes: Vec<_> = (0..PROCESSES)
        .map(|number| {
            Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "action_process", "--nocapture"])
                .env(ROOT, &root)
                .env(PROCESS, number.to_string())
                .env(ACTIONS, actions.to_string())
                .env("ARGANI_TEST_ACCESS_LOG", root.join(ACCESS_LOG))
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        })
        .collect();
    fs::write(root.join("start"), "").unwrap();
    hook_load(&root, events);
    let statuses: Vec<_> = processes.iter_mut().map(|p| p.wait().unwrap()).collect();
    assert!(statuses.iter().all(|s| s.success()), "{statuses:?}");

    let done: Vec<Value> = (0..PROCESSES)
        .flat_map(|number| {
            let content = fs::read(root.join(format!("done-{number}.json"))).unwrap();
            serde_json::from_slice::<Vec<Value>>(&content).unwrap()
        })
        .collect();
    let of = |kind: &'static str| {
        done.iter()
            .filter(move |entry| entry["kind"] == kind)
            .map(|entry| (entry["task"].as_str().unwrap(), &entry["value"]))
    };

    // Task numbers are unique, and every task that was created is there.
    let created: BTreeSet<&str> = of("created").map(|(task, _)| task).collect();
    assert_eq!(created.len(), of("created").count(), "a number twice");
    let mut tasks = Vec::new();
    for project in ["web", "api"] {
        for found in home.task_folders(project).unwrap() {
            let prefix = project.to_uppercase();
            let code = format!("{prefix}-{}", found.number.unwrap());
            tasks.push(home.find_task(&code, None).unwrap());
        }
    }
    let codes: BTreeSet<String> = tasks.iter().map(|task| task.code.to_string()).collect();
    assert_eq!(codes.len(), created.len() + SHARED.len());
    assert!(created.iter().all(|task| codes.contains(*task)));

    // No history line is damaged, and nothing that was recorded is missing.
    let mut histories = BTreeMap::new();
    for task in &tasks {
        lines(&task.folder.join("history.jsonl"));
        let history = History::read(&task.folder).unwrap();
        assert_eq!(history.skipped_lines, 0, "{}", task.code);
        check_holders(&task.code.to_string(), &history);
        histories.insert(task.code.to_string(), history);
    }
    let claim_entries = |task: &str, wanted: fn(ClaimAction) -> bool, session: &Value| {
        histories[task].entries.iter().any(|entry| {
            matches!(&entry.event, Event::Claim { action, session: found, .. }
                if wanted(*action) && session == found.as_str())
        })
    };
    for (task, session) in of("claimed") {
        let taken = |action| action != ClaimAction::Release;
        assert!(claim_entries(task, taken, session), "{task} {session}");
    }
    for (task, session) in of("released") {
        let released = |action| action == ClaimAction::Release;
        assert!(claim_entries(task, released, session), "{task} {session}");
    }
    let mut runs = BTreeSet::new();
    for (task, run) in of("ran") {
        let number = u32::try_from(run.as_u64().unwrap()).unwrap();
        assert!(runs.insert((task, number)), "{task}: run {number} twice");
        let entries = histories[task]
            .entries
            .iter()
            .filter(|entry| matches!(&entry.event, Event::Run(record) if record.run.run == number));
        assert_eq!(entries.count(), 1, "{task}: run {number}");
    }
    // Every part of the mix did happen.
    for kind in [
        "answered",
        "cancelled",
        "split",
        "claimed",
        "ran",
        "released",
        "event",
        "limited",
        "copied",
    ] {
        assert!(of(kind).next().is_some(), "{kind}");
    }

    println!("lock-timeout: {}", of("lock-timeout").count());
    check_lock_order(&root);
    // NFR-ARC-002: whether it got the lock or not, no request waited longer than the limit and 1 s.
    let longest = longest_lock_wait(&root.join(ACCESS_LOG)).unwrap();
    println!("longest wait for a lock: {longest:?}");
    assert!(
        longest <= WAIT_LIMIT + Duration::from_secs(1),
        "{longest:?}"
    );

    // The event log holds every line of the actions, whole.
    let mut written = 0;
    for entry in fs::read_dir(home.events_folder()).unwrap() {
        let found = lines(&entry.unwrap().path());
        written += found
            .iter()
            .filter(|l| l["event"] == "concurrency-test")
            .count();
    }
    assert_eq!(written, of("event").count());

    // The ledger is whole, and the index is readable or can be rebuilt.
    lines(&home.ledger_file());
    let recorded = ledger::read(&home).unwrap();
    assert_eq!(recorded.skipped_lines, 0);
    let numbers: BTreeSet<String> = recorded
        .task_numbers()
        .map(|(prefix, _, number)| format!("{prefix}-{number}"))
        .collect();
    assert!(codes.iter().all(|code| numbers.contains(code)));
    let summaries = recorded.tasks();
    let summarized: BTreeSet<&str> = summaries.keys().map(|(_, task)| *task).collect();
    for (task, _) in of("cancelled") {
        assert!(summarized.contains(task), "{task}");
    }
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 1,
    };
    let guard = locks.acquire(&lock, &holder()).unwrap();
    index::refresh(&home, &guard).unwrap();
    drop(guard);
    assert!(index::read(&home).is_some());

    // With the actions over, the hooks have every claim of their sessions to write beside,
    // and change none of the records.
    for (session, code) in HOOK_SESSIONS.iter().zip(SHARED) {
        let task = home.find_task(code, None).unwrap();
        let lock = Lock::Task {
            project: task.project.clone(),
            number: task.code.number,
        };
        let guard = locks.acquire(&lock, &holder()).unwrap();
        let request = StartRequest {
            agent_session: Some((*session).to_owned()),
            project_dir: None,
            takeover: true,
        };
        let claim = home.task_claim(&task, &guard);
        let started = claim.start(SystemTime::now(), &request).unwrap();
        // The hooks keep the activity of a claim only while an agent of it runs.
        let run = Step {
            role: "builder".to_owned(),
            agent: "argani:builder".to_owned(),
            stage: "needs-build".to_owned(),
            revision: 1,
            ..Step::default()
        };
        claim
            .start_run(
                SystemTime::now(),
                &started.claim.session,
                run,
                None,
                Vec::new(),
            )
            .unwrap();
    }
    let kept = records(&home, &tasks);
    hook_load(&root, events);
    assert_eq!(records(&home, &tasks), kept);
    for code in SHARED {
        let task = home.find_task(code, None).unwrap();
        let file = home.activity_file(&task.project, task.code.number);
        serde_json::from_slice::<Value>(&fs::read(file).unwrap()).unwrap();
    }
}

// req: FR-BRD-025 AC 4
#[test]
fn keeps_the_home_whole_under_eight_processes() {
    run(100, 20);
}

/// For the nightly suite.
#[test]
#[ignore = "the full load of NFR-BRD-003 takes minutes"]
fn keeps_the_home_whole_under_the_full_load() {
    run(1000, 200);
}
