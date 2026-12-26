//! What the first write of a day does to the event log, the changes of a time limit, and the
//! arguments of `check` that would leave the task folder.

use super::cli_actions::*;
use super::cli_rounds::*;
use super::*;

/// 91 days before the clock of the tests.
const EXPIRED: &str = "2025-11-30";

fn event_file(fixture: &Fixture) -> PathBuf {
    fixture.home().join(format!("events/{EXPIRED}.jsonl"))
}

/// A task with an intent to approve and an event log file that is due.
fn with_an_old_log() -> Fixture {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &intent());
    fs::create_dir_all(fixture.home().join("events")).unwrap();
    let event = r#"{"ts":"2025-11-30T10:00:00.000Z","schemaVersion":1,"event":"command","source":"binary","command":"secret-word","exitCode":0}"#;
    fs::write(event_file(&fixture), format!("{event}\n")).unwrap();
    fixture
}

fn ledger(fixture: &Fixture) -> Vec<Value> {
    let content = fs::read_to_string(fixture.home().join("ledger.jsonl")).unwrap_or_default();
    content
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn of_type<'e>(entries: &'e [Value], wanted: &str) -> Vec<&'e Value> {
    let of_type = |entry: &&Value| entry.as_object().unwrap().values().any(|v| v == wanted);
    entries.iter().filter(of_type).collect()
}

fn only_numbers(value: &Value) -> bool {
    match value {
        Value::Number(_) => true,
        Value::Object(map) => map.values().all(only_numbers),
        _ => false,
    }
}

// req: FR-BRD-016 AC 5
#[test]
fn keeps_an_old_log_until_the_ledger_has_its_counts() {
    let fixture = with_an_old_log();
    let file = fixture.home().join("ledger.jsonl");
    fs::write(&file, "").unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o400)).unwrap();

    fixture.json(&["task", "approve", "WEB-12", "intent"], "");

    assert!(event_file(&fixture).exists());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    sync(&fixture);
    assert!(!event_file(&fixture).exists());
    let entries = ledger(&fixture);
    let found = of_type(&entries, "events-summary");
    assert_eq!(found.len(), 1, "{entries:?}");
    assert!(only_numbers(&found[0]["counts"]), "{}", found[0]);
    assert!(
        !found[0].to_string().contains("secret-word"),
        "{}",
        found[0]
    );
}

// req: FR-BRD-016 AC 6
#[test]
fn does_not_clean_the_log_for_a_look_at_the_board() {
    let fixture = with_an_old_log();
    let before = fs::read(fixture.home().join("ledger.jsonl")).ok();

    let (exit, value) = fixture.json(&["board", "--all"], "");

    assert_eq!(exit, 0, "{value}");
    assert!(event_file(&fixture).exists());
    assert_eq!(fs::read(fixture.home().join("ledger.jsonl")).ok(), before);
}

// req: FR-BRD-016 AC 8
#[test]
fn cleans_once_for_two_first_writes_of_a_day() {
    let fixture = with_an_old_log();
    let start = || {
        fixture
            .command(&["task", "sync", "WEB-12"])
            .spawn()
            .unwrap()
    };

    for child in [start(), start()] {
        assert!(child.wait_with_output().unwrap().status.success());
    }

    let entries = ledger(&fixture);
    assert_eq!(of_type(&entries, "events-cleanup").len(), 1, "{entries:?}");
    assert_eq!(of_type(&entries, "events-summary").len(), 1, "{entries:?}");
}

// req: FR-BRD-015 AC 2
#[test]
fn shows_a_changed_time_limit_with_its_reason() {
    let fixture = task_fixture();
    specified(&fixture, false);
    let session = ["factory", "time-limit", "WEB-12", "--session", SESSION];
    let input = r#"{"limit":"45m","reason":"migrasi data"}"#;

    let (exit, value) = fixture.json(&session, input);

    assert_eq!(exit, 0, "{value}");
    let (exit, value) = fixture.json(&["board", "--write"], "");
    assert_eq!(exit, 0, "{value}");
    let board = fs::read_to_string(fixture.home().join("board.json")).unwrap();
    let board: Value = serde_json::from_str(&board).unwrap();
    let limit = &shown(&fixture)["timeLimit"];
    assert!(board.to_string().contains(&limit["changes"].to_string()));
    assert_eq!(limit["limitMinutes"], 45, "{limit}");
    let change = limit["changes"][0].to_string();
    for part in ["30", "45", "migrasi data"] {
        assert!(change.contains(part), "{change}");
    }
    let history = read(&fixture, "history.jsonl");
    let entry = history
        .lines()
        .find(|line| line.contains("time-limit-changed"));
    let entry: Value = serde_json::from_str(entry.unwrap()).unwrap();
    assert!(entry.to_string().contains("30"), "{entry}");
    assert!(entry.to_string().contains("45"), "{entry}");
}

// req: FR-ARC-024 AC 1
#[test]
fn refuses_a_path_given_to_the_check_without_reading_it() {
    let fixture = task_fixture();
    put(&fixture, "spec.md", "x");
    let spec = fixture.task().join("spec.md");
    fs::set_permissions(&spec, fs::Permissions::from_mode(0o000)).unwrap();
    let package = fixture.root.join("package/native");
    let target = match std::env::consts::OS {
        "macos" => format!("{}-apple-darwin", std::env::consts::ARCH),
        _ => format!("{}-unknown-linux-musl", std::env::consts::ARCH),
    };
    fs::create_dir_all(package.join(&target)).unwrap();
    let launcher = package.join("argani");
    fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("launcher/argani.sh"),
        &launcher,
    )
    .unwrap();
    let binary = fixture.command(&[]).get_program().to_owned();
    symlink(binary, package.join(target).join("argani")).unwrap();

    let by_name = fixture.call(&["check", &spec.display().to_string(), "--json"], b"");
    let mut command = Command::new("sh");
    command
        .arg(&launcher)
        .args(["check", "/tmp/x/spec.md", "--json"])
        .env_clear()
        // An instrumented binary would otherwise write its profile into the working directory.
        .envs(std::env::var_os("LLVM_PROFILE_FILE").map(|path| ("LLVM_PROFILE_FILE", path)))
        .env("PATH", "/usr/bin:/bin")
        .env("HOME", &fixture.root)
        .env("ARGANI_HOME", fixture.home());
    let by_launcher = command.output().unwrap();

    for output in [by_name, by_launcher] {
        let (exit, value) = line(&output);
        assert_eq!((exit, key(&value)), (2, "usage"), "{value}");
        assert!(message(&value).contains("<task> <nama berkas>"), "{value}");
    }
}
