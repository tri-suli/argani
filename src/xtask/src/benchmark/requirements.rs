//! The performance requirements of the release binary that need a generated Argani home. Each
//! function writes its data, proves that the calls do their work, measures, and says whether
//! every target is met. An error means that there is nothing to judge, and stops the run.

use std::fs::{self, File, TryLockError};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use serde_json::{Value, json};

use super::call::Call;
use super::data::{self, Home};
use super::operation::{Counts, Expected, Limit, Operation, Time, judge, sample};

/// How much data the homes hold.
pub struct Scale {
    /// Tasks of the board of one project.
    pub board_tasks: u32,
    /// Projects and tasks of each of the board of all projects.
    pub projects: u32,
    pub tasks: u32,
    pub hook_projects: u32,
    pub hook_tasks: u32,
    pub messages: usize,
    pub transcript_bytes: usize,
}

impl Scale {
    /// As the requirements name it.
    pub const REQUIRED: Self = Self {
        board_tasks: 200,
        projects: 20,
        tasks: 100,
        hook_projects: 10,
        hook_tasks: 10,
        messages: 2000,
        transcript_bytes: 20 * 1024 * 1024,
    };
}

pub struct Setup<'a> {
    /// Where the homes are written.
    pub folder: PathBuf,
    pub launcher: &'a Path,
    pub binary: &'a Path,
    pub scale: &'a Scale,
}

fn written<T>(result: io::Result<T>) -> Result<T, String> {
    result.map_err(|error| format!("benchmark: cannot write the data: {error}"))
}

impl Setup<'_> {
    fn call(&self, home: &Home, command: &[&str], directory: &Path) -> Call {
        Call {
            command: command.iter().map(|&part| part.to_owned()).collect(),
            directory: directory.to_owned(),
            input: None,
            user_home: home.user.clone(),
            argani_home: home.root(),
            capture: self.folder.join("capture"),
        }
    }

    /// `argani <arguments>`, called directly.
    fn direct(&self, home: &Home, arguments: &[&str]) -> Call {
        let binary = self.binary.display().to_string();
        let command: Vec<&str> = [binary.as_str()]
            .into_iter()
            .chain(arguments.iter().copied())
            .collect();
        self.call(home, &command, &home.user)
    }

    /// The hook call of `event` with `input`, through the launcher or directly.
    fn hook(
        &self,
        home: &Home,
        launched: bool,
        event: &str,
        input_name: &str,
        input: &Value,
    ) -> Result<Call, String> {
        let file = home.user.join(format!("input/{input_name}.json"));
        written(data::write(&file, &input.to_string()))?;
        let mut call = if launched {
            let launcher = self.launcher.display().to_string();
            self.call(home, &["sh", &launcher, "hook", event], &home.user)
        } else {
            self.direct(home, &["hook", event])
        };
        call.input = Some(file);
        Ok(call)
    }

    /// The home of the hooks, checked by the board.
    fn hook_home(&self, name: &str, time: &mut Time<'_>) -> Result<Home, String> {
        let scale = self.scale;
        let home = written(data::hook_home(
            &self.folder.join(name),
            scale.hook_projects,
            scale.hook_tasks,
            SystemTime::now(),
        ))?;
        let claimed = scale.hook_projects.min(data::CLAIMED) as usize;
        let others = (scale.hook_projects * scale.hook_tasks) as usize - claimed;
        let stages = vec![("needs-intake", claimed), (data::STAGE, others)];
        verify(self, &home, scale.hook_projects, stages, time)?;
        Ok(home)
    }
}

/// What every input of the claimed task of the first project has.
fn input(home: &Home, agent: Option<&str>, rest: &Value) -> Value {
    let mut input = json!({"session_id": data::session(1),
        "cwd": home.working_directory(1)});
    if let Some(agent) = agent {
        input["agent_type"] = json!(agent);
        input["agent_id"] = json!("instance-1");
    }
    for (key, value) in rest.as_object().into_iter().flatten() {
        input[key] = value.clone();
    }
    input
}

/// The write of the intent of the claimed task by its running intake agent.
fn intent_write(home: &Home) -> Value {
    let file = home.task(1, 1).join("intent.md");
    input(
        home,
        Some("argani:intake"),
        &json!({"tool_name": "Write",
            "tool_input": {"file_path": file, "content": data::written_intent()}}),
    )
}

/// Only the board says what the files of a home amount to: no problem, and these stages.
fn verify(
    setup: &Setup<'_>,
    home: &Home,
    projects: u32,
    stages: Vec<(&'static str, usize)>,
    time: &mut Time<'_>,
) -> Result<(), String> {
    let board = Operation {
        name: "board of the generated data",
        call: setup.direct(home, &["board", "--all"]),
        expected: Expected::Board {
            projects: projects as usize,
            stages,
        },
        limits: &[],
    };
    sample(&board, time).map(drop)
}

/// Runs each operation once, so that wrong data stops the run before anything is measured.
fn prove(operations: &[Operation], time: &mut Time<'_>) -> Result<(), String> {
    for operation in operations {
        sample(operation, time)?;
    }
    Ok(())
}

/// NFR-ARC-001, and with it NFR-TEC-002: what it costs to start the binary.
pub fn start_cost(
    setup: &Setup<'_>,
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<bool, String> {
    let home = setup.hook_home("start", time)?;
    let write = intent_write(&home);
    let operations = [
        Operation {
            name: "start: argani --version",
            call: setup.direct(&home, &["--version"]),
            expected: Expected::Success,
            limits: &[Limit::P95(10)],
        },
        Operation {
            name: "start: hook before-write 20 KB",
            call: setup.hook(&home, false, "before-write", "intent-write", &write)?,
            expected: Expected::Allow,
            limits: &[Limit::P95(50)],
        },
    ];
    prove(&operations, time)?;
    let counts = Counts {
        warmup: 10,
        samples: 200,
    };
    judge("NFR-ARC-001", counts, &operations, time, say)
}

/// NFR-ART-002: the checker on one large artifact, and the stage of one task.
pub fn checker_and_stage(
    setup: &Setup<'_>,
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<bool, String> {
    let home = written(Home::create(&setup.folder.join("stage")))?;
    written(home.add_project(1))?;
    written(home.add_reviewed_task(1, 1))?;
    written(home.add_large_task(1, 2, data::CHECKED_SPEC))?;
    let code = |number| format!("{}-{number}", data::prefix(1));
    let operations = [
        // Not `verification.md`, whose check looks for programs on `PATH`: the requirement leaves
        // that out.
        Operation {
            name: "check of a 200 KB artifact",
            call: setup.direct(&home, &["check", &code(2), "spec.md"]),
            expected: Expected::Checked,
            limits: &[Limit::P95(50)],
        },
        // The subcommand that does the least beside deriving the stage of one task: it also takes
        // the lock and compares the records, so its time is an upper bound.
        Operation {
            name: "task sync (stage of one task)",
            call: setup.direct(&home, &["task", "sync", &code(1)]),
            expected: Expected::Synced,
            limits: &[Limit::P95(100)],
        },
    ];
    let stages = vec![(data::STAGE, 1), ("needs-spec-approval", 1)];
    verify(setup, &home, 1, stages.clone(), time)?;
    prove(&operations, time)?;
    let passed = judge("NFR-ART-002", Counts::DEFAULT, &operations, time, say)?;
    // An answer of `task sync` does not name the stage, so the board says that it stayed.
    verify(setup, &home, 1, stages, time)?;
    Ok(passed)
}

/// The processor time of the processes that have ended and were waited for, in clock ticks of
/// 10 ms, as `/proc` counts it.
fn children_ticks() -> Option<u64> {
    let stat = fs::read_to_string("/proc/self/stat").ok()?;
    // The name of the process may hold spaces; the fields after it are counted from its end.
    let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
    let user: u64 = fields.get(13)?.parse().ok()?;
    let system: u64 = fields.get(14)?.parse().ok()?;
    Some(user + system)
}

/// NFR-BRD-001: the board of one project, and of all projects.
pub fn board(
    setup: &Setup<'_>,
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<bool, String> {
    let scale = setup.scale;
    let counts = Counts {
        warmup: Counts::DEFAULT.warmup,
        samples: 100,
    };
    let mut passed = true;
    for (name, folder, projects, tasks, limits) in [
        (
            "board of one project",
            "board-one",
            1,
            scale.board_tasks,
            &[Limit::P95(300)],
        ),
        (
            "board of all projects",
            "board-all",
            scale.projects,
            scale.tasks,
            &[Limit::P95(1500)],
        ),
    ] {
        let home = written(data::board_home(
            &setup.folder.join(folder),
            projects,
            tasks,
        ))?;
        let directory = home.working_directory(1).display().to_string();
        let arguments: &[&str] = if projects == 1 {
            &["board", "--dir", &directory]
        } else {
            &["board", "--all"]
        };
        let operations = [Operation {
            name,
            call: setup.direct(&home, arguments),
            expected: Expected::Board {
                projects: projects as usize,
                stages: vec![(data::STAGE, (projects * tasks) as usize)],
            },
            limits,
        }];
        say(format!(
            "data of '{name}': projects: {projects}, tasks: {}",
            projects * tasks
        ));
        prove(&operations, time)?;
        let before = children_ticks();
        passed &= judge("NFR-BRD-001", counts, &operations, time, say)?;
        if let (Some(before), Some(after)) = (before, children_ticks()) {
            let calls = (counts.warmup + counts.samples) as f64;
            say(format!(
                "NFR-BRD-001: CPU time of one computation of '{name}': {:.3} ms",
                (after - before) as f64 * 10.0 / calls
            ));
        }
    }
    Ok(passed)
}

/// The lines of the event log with this event.
fn events(home: &Home, name: &str) -> Result<Vec<Value>, String> {
    let read = || -> io::Result<Vec<Value>> {
        let mut found = Vec::new();
        for entry in fs::read_dir(home.root().join("events"))? {
            let lines = fs::read_to_string(entry?.path())?;
            found.extend(
                lines
                    .lines()
                    .filter_map(|line| serde_json::from_str::<Value>(line).ok())
                    .filter(|event| event["event"] == name),
            );
        }
        Ok(found)
    };
    read().map_err(|error| format!("benchmark: cannot read the event log: {error}"))
}

/// Every one of `calls` must have left its event, and no hook may have failed.
fn effects(home: &Home, calls: usize, names: &[&str], tokens: u64) -> Result<(), String> {
    if let Some(error) = events(home, "hook-error")?.first() {
        return Err(format!("benchmark: a hook failed: {error}"));
    }
    for &name in names {
        let found = events(home, name)?;
        let complete = found
            .iter()
            .filter(|event| {
                name != "agent-stop"
                    || event["tokens"]["total"] == tokens && !event["run"].is_null()
            })
            .count();
        if complete != calls || found.len() != calls {
            return Err(format!(
                "benchmark: {calls} calls must leave {calls} complete '{name}' events, \
                 found {complete} of {}: {}",
                found.len(),
                found.first().unwrap_or(&Value::Null)
            ));
        }
    }
    Ok(())
}

/// Another holder of the lock of the claimed task, for as long as the file is open.
fn hold_lock(home: &Home) -> Result<File, String> {
    let path = home.lock_file(1, 1);
    written(data::write(&path, ""))?;
    let holder = written(File::open(&path))?;
    written(holder.lock())?;
    match written(File::open(&path))?.try_lock() {
        Err(TryLockError::WouldBlock) => Ok(holder),
        _ => Err("benchmark: the lock of the task is not held".into()),
    }
}

fn stop_input(home: &Home, path: &Path) -> Value {
    input(
        home,
        Some("argani:builder"),
        &json!({"agent_transcript_path": path}),
    )
}

/// NFR-HOK-001: every kind of hook call, through the launcher, while the task lock is held.
pub fn hooks(
    setup: &Setup<'_>,
    time: &mut Time<'_>,
    say: &mut dyn FnMut(String),
) -> Result<bool, String> {
    let scale = setup.scale;
    let home = setup.hook_home("hooks", time)?;
    let task = home.task(1, 1);
    let inside = task.join("request.md");
    let outside = home.working_directory(1).join("index.html");
    written(data::write(&outside, "<main></main>\n"))?;
    let transcript = home.user.join("transcript.jsonl");
    let tokens = written(data::transcript(
        &transcript,
        &task,
        scale.messages,
        scale.transcript_bytes,
    ))?;
    let builder = Some("argani:builder");
    let read = |path: &Path| {
        input(
            &home,
            None,
            &json!({"tool_name": "Read", "tool_input": {"file_path": path}}),
        )
    };
    let outside_write = input(
        &home,
        builder,
        &json!({"tool_name": "Write",
            "tool_input": {"file_path": outside, "content": "<main></main>\n"}}),
    );
    let command = format!("echo x > '{}'", task.join("build.md").display());
    let shell = input(
        &home,
        builder,
        &json!({"tool_name": "Bash", "tool_input": {"command": command}}),
    );
    let started = input(&home, builder, &json!({}));
    let used = input(&home, None, &json!({"tool_name": "Bash"}));
    let _lock = hold_lock(&home)?;

    let activity = home.activity_file(1, 1);
    let operation = |name, event: &str, file: &str, input: &Value, expected| {
        Ok::<_, String>(Operation {
            name,
            call: setup.hook(&home, true, event, file, input)?,
            expected,
            limits: &[Limit::P95(100), Limit::P99(200)],
        })
    };
    let operations = [
        operation(
            "before-write inside the home",
            "before-write",
            "write-inside",
            &intent_write(&home),
            Expected::Allow,
        )?,
        operation(
            "before-write outside the home",
            "before-write",
            "write-outside",
            &outside_write,
            Expected::Silent,
        )?,
        operation(
            "before-read inside a task",
            "before-read",
            "read-inside",
            &read(&inside),
            Expected::Allow,
        )?,
        operation(
            "before-read outside a task",
            "before-read",
            "read-outside",
            &read(&outside),
            Expected::Silent,
        )?,
        operation(
            "before-shell",
            "before-shell",
            "shell",
            &shell,
            Expected::Deny,
        )?,
        operation(
            "agent-start",
            "agent-start",
            "start",
            &started,
            Expected::Silent,
        )?,
        operation(
            "agent-stop 20 MB transcript",
            "agent-stop",
            "stop",
            &stop_input(&home, &transcript),
            Expected::Silent,
        )?,
        operation(
            "after-tool",
            "after-tool",
            "after-tool",
            &used,
            Expected::Activity(activity),
        )?,
    ];
    let recorded = ["write-denied", "agent-start", "agent-stop"];
    prove(&operations, time)?;
    effects(&home, 1, &recorded, tokens)?;
    let counts = Counts::DEFAULT;
    let passed = judge("NFR-HOK-001", counts, &operations, time, say)?;
    let mut calls = 1 + counts.warmup + counts.samples;
    effects(&home, calls, &recorded, tokens)?;

    // Measured and reported only: the targets end at the size of the fixture.
    let large = home.user.join("transcript-large.jsonl");
    let large_tokens = written(data::transcript(
        &large,
        &task,
        scale.messages * 5,
        scale.transcript_bytes * 5,
    ))?;
    let counts = Counts {
        warmup: 2,
        samples: 20,
    };
    let above = [Operation {
        name: "agent-stop 100 MB, no target",
        call: setup.hook(
            &home,
            true,
            "agent-stop",
            "stop-large",
            &stop_input(&home, &large),
        )?,
        expected: Expected::Silent,
        limits: &[],
    }];
    judge("NFR-HOK-001", counts, &above, time, say)?;
    calls = counts.warmup + counts.samples;
    let found = events(&home, "agent-stop")?;
    let complete = found
        .iter()
        .filter(|event| event["tokens"]["total"] == large_tokens)
        .count();
    if complete != calls {
        return Err(format!(
            "benchmark: {calls} calls with the large transcript left {complete} events with \
             its tokens"
        ));
    }
    Ok(passed)
}

#[cfg(test)]
mod tests;
