//! What the tests of the actions on a task share: the files of a task at each stage, and calls.

use argani_platform::lock::Lock;

use super::*;

pub(crate) const OTHER_SESSION: &str = "ffffffffffffffffffffffffffffffff";

pub(crate) fn fixture_file(name: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/server/fixtures")
        .join(name);
    fs::read_to_string(path).unwrap()
}

pub(crate) fn approved(document: &str) -> String {
    document.replace("Status: draft", "Status: approved by argani on 2026-12-05")
}

pub(crate) fn intent() -> String {
    fixture_file("intent/valid-contact-page.md")
}

/// The task with its `task.json` and a fake `npm` on `PATH`.
pub(crate) fn task_fixture() -> Fixture {
    let mut fixture = Fixture::new();
    let web = fixture.root.join("web");
    let data = json!({"schemaVersion": 1, "createdAt": CLOCK, "workingDirectory": web,
        "projectRoot": web, "continues": null, "continuesEdited": false, "splitFrom": null,
        "splitIndex": null, "splitReason": null, "after": []});
    put(&fixture, "task.json", &data.to_string());
    let programs = fixture.root.join("bin");
    fs::create_dir(&programs).unwrap();
    fs::write(programs.join("npm"), "#!/bin/sh\n").unwrap();
    fs::set_permissions(programs.join("npm"), fs::Permissions::from_mode(0o755)).unwrap();
    fixture
        .environment
        .push(("PATH", programs.display().to_string()));
    fixture
}

pub(crate) fn put(fixture: &Fixture, name: &str, content: &str) {
    let path = fixture.task().join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

pub(crate) fn read(fixture: &Fixture, name: &str) -> String {
    fs::read_to_string(fixture.task().join(name)).unwrap_or_default()
}

/// The intent approved; the spec and its verification drafted or approved.
pub(crate) fn specified(fixture: &Fixture, spec_approved: bool) {
    put(fixture, "intent.md", &approved(&intent()));
    let spec = fixture_file("spec/valid-contact-page.md");
    let spec = if spec_approved { approved(&spec) } else { spec };
    put(fixture, "spec.md", &spec);
    let verification = fixture_file("verification/valid-command-and-agent-check.md")
        .replace("quote, screenshot", "quote");
    put(fixture, "verification.md", &verification);
}

/// A claim of `WEB-12` that `session` holds now.
pub(crate) fn claim(fixture: &Fixture, session: &str) {
    let claim = json!({"schemaVersion": 1, "session": session, "agentSession": null,
        "claimedAt": CLOCK, "lastActivityAt": CLOCK, "hookCheckedAt": CLOCK, "waiting": false,
        "waitUntil": null, "runningAgents": []});
    let home = argani_core::home::ArganiHome::locate(Some(fixture.home().as_os_str()), None);
    let file = home.unwrap().claim_file("web", 12);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, claim.to_string()).unwrap();
}

/// Takes the lock of `WEB-12` as another process would; released when dropped.
pub(crate) fn hold_task_lock(fixture: &Fixture) -> fs::File {
    let lock = Lock::Task {
        project: "web".to_owned(),
        number: 12,
    };
    let path = lock.path(&fixture.home()).unwrap();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let file = fs::File::create(path).unwrap();
    file.lock().unwrap();
    file
}

/// Every message of an output as one text.
pub(crate) fn messages(value: &Value) -> String {
    let all = value["messages"].as_array().into_iter().flatten();
    all.filter_map(|found| found["text"].as_str())
        .collect::<Vec<_>>()
        .join("\n")
}
