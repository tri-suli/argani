//! `argani project register`: registers a project, adds a directory to one, or updates one.

use std::path::{Path, PathBuf};

use argani_platform::clock;
use argani_platform::lock::{ActionLocks, Holder};
use serde_json::{Map, Value, json};

use crate::cli::answer::Answer;
use crate::cli::call::Call;
use crate::cli::result::ResultKind;

/// `input` is the JSON object of the answers of `/argani:init`.
pub fn run(call: &Call, input: &str, directory: Option<&Path>) -> Answer {
    let Ok(settings) = serde_json::from_str::<Map<String, Value>>(input) else {
        return call.usage();
    };
    let directory = directory
        .map(Path::to_owned)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")));
    let holder = Holder {
        pid: std::process::id(),
        action: call.name.clone(),
        task: None,
        session: None,
        since: clock::rfc3339(clock::now()),
    };
    let locks = ActionLocks::new(call.home.root());
    match call.home.register(&locks, &holder, &directory, settings) {
        Ok(project) => {
            let mut answer = Answer::new(ResultKind::Ok);
            answer.data = Map::from_iter([
                ("project".to_owned(), json!(project.name)),
                ("prefix".to_owned(), json!(project.prefix)),
                ("paths".to_owned(), json!(project.paths)),
            ]);
            answer
        }
        Err(error) => call.failed(&error),
    }
}
