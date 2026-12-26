//! A real task in its own Argani home, where the folder of a state is written and the actions of
//! the core library run.

use std::fs;
use std::path::Path;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use argani_core::actions::{Actions, Answer, QuestionReply, Reply, Target, Via};
use argani_core::checker::Environment;
use argani_core::home::{ArganiHome, FoundTask, Project, TaskCode, TaskSnapshot};
#[cfg(debug_assertions)]
use argani_platform::Operation;
use argani_platform::lock::{ActionLocks, Holder};
#[cfg(debug_assertions)]
use argani_platform::test_interface::{record, stop_after};
use serde_json::{Map, json};

use super::folder::Folder;
use super::steps::{self, Step};

/// The Argani home of one worker, with project `web` and the folder of task `WEB-1`.
pub struct Bench {
    /// Removed with the bench.
    _folder: tempfile::TempDir,
    home: ArganiHome,
    task: FoundTask,
    holder: Holder,
    pub project: Project,
}

/// A memory file system where the machine has one, so that a run is not the speed of its disk.
pub fn temporary_folder() -> tempfile::TempDir {
    let memory = Path::new("/dev/shm");
    if memory.is_dir() {
        tempfile::tempdir_in(memory).unwrap()
    } else {
        tempfile::tempdir().unwrap()
    }
}

pub fn holder() -> Holder {
    Holder {
        pid: std::process::id(),
        action: "test".to_owned(),
        task: None,
        session: None,
        since: "2026-12-05T10:00:00.000Z".to_owned(),
    }
}

/// An Argani home in `folder` with the project `web`.
pub fn home(folder: &Path) -> ArganiHome {
    let root = folder.canonicalize().unwrap();
    let home = ArganiHome::locate(Some(root.join("home").as_os_str()), None).unwrap();
    let directory = root.join("web");
    fs::create_dir_all(&directory).unwrap();
    let settings = Map::from_iter([("verifyCommand".to_owned(), json!("npm test"))]);
    let locks = ActionLocks::new(home.root());
    home.register_project(&locks, &holder(), "web", "WEB", &directory, settings)
        .unwrap();
    home
}

/// Writes `folder` over whatever `path` holds.
pub fn write_folder(path: &Path, folder: &Folder) {
    match fs::remove_dir_all(path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
        _ => {}
    }
    for (name, content) in &folder.files {
        let file = path.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }
    for name in &folder.empty_folders {
        fs::create_dir_all(path.join(name)).unwrap();
    }
}

fn now() -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(1_796_464_800)
}

/// Where a `-crash` step stops its action.
#[cfg(debug_assertions)]
fn is_stop_of(step: Step, operation: Operation, path: &Path) -> bool {
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or_default();
    let round_folder = operation == Operation::CreateDirectory && name.starts_with("round-");
    match step {
        // After the round file of the note, before the entry is marked answered.
        Step::AnswerNoteCrash => operation == Operation::Rename && name == "review-human.md",
        // After the round folder, before its first file.
        _ => round_folder,
    }
}

impl Bench {
    pub fn new() -> Self {
        let folder = temporary_folder();
        let home = home(folder.path());
        let task = FoundTask {
            project: "web".to_owned(),
            code: TaskCode::parse("WEB-1").unwrap(),
            slug: "a".to_owned(),
            folder: home.tasks_folder("web").join("01-a"),
            title: "Add a contact page".to_owned(),
        };
        let project = home.project("web").unwrap();
        Self {
            _folder: folder,
            home,
            task,
            holder: holder(),
            project,
        }
    }

    pub fn write(&self, folder: &Folder) {
        // Each action adds to the ledger of the home and reads the whole of it, so a run over many
        // states would slow down with every state.
        match fs::remove_file(self.home.root().join("ledger.jsonl")) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => panic!("{error}"),
            _ => {}
        }
        write_folder(&self.task.folder, folder);
    }

    pub fn read(&self) -> TaskSnapshot {
        TaskSnapshot::read(&self.task.folder).unwrap()
    }

    /// Runs `action` with fresh locks, as each call of the binary does.
    fn run(&self, step: Step) -> Result<(), String> {
        let locks = ActionLocks::new(self.home.root());
        let actions = Actions {
            home: &self.home,
            locks: &locks,
            holder: &self.holder,
            clock: &now,
            pending: Default::default(),
        };
        let environment = Environment {
            program_exists: &|_| true,
            screenshot_tool: true,
            recorded_criteria: &[],
            working_file: &|_| None,
        };
        let task = &self.task;
        let answer = |reply| {
            let answer = Answer {
                visit: None,
                reply,
                via: Via::Cli,
            };
            actions.answer(task, &answer, &environment).map(drop)
        };
        let revise = |target| {
            actions
                .revise(task, target, "change it", Via::Cli)
                .map(drop)
        };
        let done = match step {
            Step::ApproveIntent => actions
                .approve(task, Target::Intent, None, &environment)
                .map(drop),
            Step::ApproveSpec => actions
                .approve(task, Target::Spec, None, &environment)
                .map(drop),
            Step::SyncCopy | Step::SyncEntry => actions.sync(task, None).map(drop),
            Step::Answer(steps::Answer::Text) => {
                let reply = QuestionReply::Text("yes".to_owned());
                answer(Reply::Questions(vec![(1, reply)]))
            }
            Step::Answer(steps::Answer::Note)
            | Step::AnswerNoteCrash
            | Step::AnswerNoteFolderCrash => answer(Reply::Note("keep going".to_owned())),
            Step::Answer(steps::Answer::CriterionResults) => answer(Reply::Results {
                results: vec![(2, true)],
                note: None,
            }),
            Step::Answer(steps::Answer::Done) => answer(Reply::Done {
                link: None,
                note: None,
            }),
            Step::Answer(steps::Answer::Retry) => answer(Reply::Retry),
            Step::Answer(steps::Answer::Cancel) => answer(Reply::Cancel),
            Step::HumanRework | Step::HumanReworkCrash => actions.rework(task, "redo it").map(drop),
            Step::ReviseIntent => revise(Target::Intent),
            Step::ReviseSpec => revise(Target::Spec),
            other => return Err(format!("no action for '{other}'")),
        };
        done.map_err(|error| format!("{error:?}"))
    }

    /// Runs the binary action of `step` on the folder that `start` writes; a `-crash` step is
    /// stopped at its point.
    pub fn take(&self, step: Step, start: &Folder) -> Result<(), String> {
        self.write(start);
        if matches!(
            step,
            Step::AnswerNoteCrash | Step::AnswerNoteFolderCrash | Step::HumanReworkCrash
        ) {
            return self.take_stopped(step, start);
        }
        self.run(step)
    }

    #[cfg(debug_assertions)]
    fn take_stopped(&self, step: Step, start: &Folder) -> Result<(), String> {
        // Once to find the operation to stop after, then again from the start.
        let (done, operations) = record(|| self.run(step));
        done?;
        let found = operations
            .iter()
            .position(|found| is_stop_of(step, found.operation, &found.path));
        // A round folder that an earlier stop left is not created again; then the action stops
        // after its first operation, before a file of the round is in place.
        let stop = found.map_or(1, |index| index + 1);
        self.write(start);
        match stop_after(stop as u64, || self.run(step)) {
            None => Ok(()),
            Some(_) => Err("the action was not stopped".to_owned()),
        }
    }

    #[cfg(not(debug_assertions))]
    fn take_stopped(&self, _: Step, _: &Folder) -> Result<(), String> {
        Err("a '-crash' step needs a build with debug assertions".to_owned())
    }

    /// The names of the folder of the task with their content, for a difference.
    pub fn listing(&self) -> String {
        let snapshot = self.read();
        let mut listing = String::new();
        for (name, content) in &snapshot.files {
            let content = String::from_utf8_lossy(content.as_deref().unwrap_or_default());
            listing += &format!("--- {name}\n{content}\n");
        }
        for name in &snapshot.folders {
            listing += &format!("--- {name}/\n");
        }
        listing
    }
}
