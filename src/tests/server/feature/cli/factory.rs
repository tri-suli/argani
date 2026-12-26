//! `factory split`, `factory time-limit`, and `factory record-link`.

use super::cli_actions::*;
use super::*;

fn factory(fixture: &Fixture, action: &str, input: &str) -> (i32, Value) {
    fixture.json(&["factory", action, "WEB-12", "--session", SESSION], input)
}

/// Each action refuses a form it does not know, a busy task, and a locked one.
fn refuses_bad_input_and_other_holders(action: &str, input: &str) {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &approved(&intent()));
    let before = read(&fixture, "history.jsonl");

    let (exit, value) = factory(&fixture, action, "{\"more\":1}");
    assert_eq!((exit, key(&value)), (2, "usage"), "{value}");
    let held = hold_task_lock(&fixture);
    let (exit, value) = factory(&fixture, action, input);
    assert_eq!((exit, key(&value)), (1, "lock-timeout"), "{value}");
    drop(held);
    claim(&fixture, OTHER_SESSION);
    let (exit, value) = factory(&fixture, action, input);
    assert_eq!((exit, key(&value)), (1, "task-busy"), "{value}");
    assert_eq!(read(&fixture, "history.jsonl"), before);
}

const SPLIT: &str = r#"{"parts":[{"index":2,"description":"Perbaiki ekspor CSV",
    "reason":"separate-deliverables","after":["origin"]}]}"#;
const LIMIT: &str = r#"{"limit":"90m","reason":"Migrasi data lebih besar"}"#;
const LINK: &str = r#"{"code":"WEB-7","kind":"fix","reason":"Memperbaiki WEB-7."}"#;

#[test]
fn refuses_a_split_that_cannot_be_made() {
    refuses_bad_input_and_other_holders("split", SPLIT);
}

#[test]
fn refuses_a_time_limit_that_cannot_be_changed_now() {
    refuses_bad_input_and_other_holders("time-limit", LIMIT);
}

#[test]
fn refuses_a_link_report_that_cannot_be_recorded_now() {
    refuses_bad_input_and_other_holders("record-link", LINK);
}

#[test]
fn creates_the_parts_of_a_split_once() {
    let fixture = task_fixture();

    let (exit, value) = factory(&fixture, "split", SPLIT);

    assert_eq!((exit, key(&value)), (0, "task-split"), "{value}");
    let part = &value["data"]["tasks"][0];
    assert_eq!(part["title"], "Perbaiki ekspor CSV", "{value}");
    assert_eq!(part["after"], json!(["WEB-12"]));
    assert_eq!(part["reason"], "separate-deliverables");
    assert!(message(&value).contains("setelah WEB-12"), "{value}");
    // The ledger has the part before any action on it.
    let ledger = fs::read_to_string(fixture.home().join("ledger.jsonl")).unwrap();
    let summary = ledger
        .lines()
        .filter(|line| line.contains("\"task-summary\"") && line.contains("\"WEB-13\""));
    assert_eq!(summary.count(), 1, "{ledger}");
    // A second report creates nothing.
    let (exit, again) = factory(&fixture, "split", SPLIT);
    assert_eq!(
        (exit, &again["data"]),
        (0, &json!({"tasks": []})),
        "{again}"
    );
}

#[test]
fn says_that_a_task_cannot_be_split() {
    let fixture = task_fixture();
    let input = r#"{"parts":[],"cannotSplit":"tidak bisa","criteriaCount":14}"#;

    let (exit, value) = factory(&fixture, "split", input);

    assert_eq!((exit, key(&value)), (1, "ac-limit-exceeded"), "{value}");
    assert!(message(&value).contains("14"), "{value}");
    assert_eq!(value["data"]["tasks"], json!([]));
}

#[test]
fn records_a_new_time_limit() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &approved(&intent()));

    let (exit, value) = factory(&fixture, "time-limit", LIMIT);

    assert_eq!(
        (exit, &value["data"]),
        (0, &json!({"applied": true})),
        "{value}"
    );
    assert!(read(&fixture, "time-limit.md").contains("To: 90m"));
    for (input, expected) in [
        (
            r#"{"limit":"90m","reason":" "}"#,
            "time-limit-reason-missing",
        ),
        (r#"{"limit":"soon","reason":"x"}"#, "time-limit-invalid"),
        (r#"{"limit":"900h","reason":"x"}"#, "action-not-allowed"),
    ] {
        let (exit, value) = factory(&fixture, "time-limit", input);
        assert_eq!((exit, key(&value)), (1, expected), "{value}");
    }
}

#[test]
fn records_a_reported_link_and_rejects_one_without_an_origin() {
    let fixture = task_fixture();

    for input in [
        LINK,
        r#"{"code":"WEB-7","kind":"duplicate","reason":"x"}"#,
        r#"{"code":"WEB-7","kind":"fix","reason":""}"#,
    ] {
        let (exit, value) = factory(&fixture, "record-link", input);
        assert_eq!(
            (exit, &value["data"]["recorded"]),
            (exit, &json!(false)),
            "{value}"
        );
        assert!(
            matches!(key(&value), "task-link-rejected" | "task-not-found"),
            "{value}"
        );
    }
}

// shortcut: refused until release phase 4, which asks the human instead (FR-FAC-030).
#[test]
fn refuses_a_time_limit_above_the_maximum_without_writing() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &approved(&intent()));
    let files = ["time-limit.md", "needs-human.md", "history.jsonl"];
    let before = files.map(|name| read(&fixture, name));

    let input = r#"{"limit":"900h","reason":"x"}"#;
    let (exit, value) = factory(&fixture, "time-limit", input);

    assert_eq!((exit, key(&value)), (1, "action-not-allowed"), "{value}");
    assert_eq!(files.map(|name| read(&fixture, name)), before);
}

#[test]
fn refuses_a_part_without_a_slug_before_it_writes_the_split() {
    let fixture = task_fixture();
    let before = read(&fixture, "history.jsonl");

    let (exit, value) = factory(
        &fixture,
        "split",
        &SPLIT.replace("Perbaiki ekspor CSV", "***"),
    );

    assert_eq!((exit, key(&value)), (3, "slug-not-derivable"), "{value}");
    assert_eq!(read(&fixture, "history.jsonl"), before);
    let (exit, value) = factory(&fixture, "split", SPLIT);
    assert_eq!((exit, key(&value)), (0, "task-split"), "{value}");
}

#[test]
fn refuses_input_that_says_more_or_less_than_its_schema() {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &approved(&intent()));
    let before = data(&fixture);

    for (action, input) in [
        (
            "split",
            SPLIT.replace("\"index\":2,", "\"index\":2,\"more\":1,"),
        ),
        (
            "split",
            r#"{"parts":[],"cannotSplit":" ","criteriaCount":14}"#.to_owned(),
        ),
        (
            "split",
            r#"{"parts":[],"cannotSplit":"x","criteriaCount":0}"#.to_owned(),
        ),
        (
            "time-limit",
            r#"{"limit":"90m","reason":"x","more":1}"#.to_owned(),
        ),
        // Two parts that would share a folder name.
        (
            "split",
            report(&[(2, "Ekspor data!", None), (3, "Ekspor data?", None)]),
        ),
    ] {
        let (exit, value) = factory(&fixture, action, &input);
        assert_eq!((exit, key(&value)), (2, "usage"), "{input}: {value}");
    }
    assert_eq!(data(&fixture), before);
}

/// A report of the parts `(index, description, after part)`.
fn report(parts: &[(u32, &str, Option<u32>)]) -> String {
    let parts: Vec<Value> = parts
        .iter()
        .map(|(index, description, after)| {
            let after = after.map_or(json!("origin"), |part| json!(part));
            json!({"index": index, "description": description,
                "reason": "separate-deliverables", "after": [after]})
        })
        .collect();
    json!({ "parts": parts }).to_string()
}

/// The codes and titles of what a split of `parts` creates.
fn split_into(fixture: &Fixture, parts: &[(u32, &str, Option<u32>)]) -> Vec<Value> {
    let (exit, value) = factory(fixture, "split", &report(parts));
    assert_eq!(exit, 0, "{value}");
    value["data"]["tasks"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// `task.json` of the task with the number of `code`.
fn part_data(fixture: &Fixture, code: &Value) -> Value {
    let number = code.as_str().and_then(|code| code.strip_prefix("WEB-"));
    let prefix = format!("{:02}-", number.unwrap().parse::<u32>().unwrap());
    let tasks = fixture.home().join("projects/web/tasks");
    let mut folders = fs::read_dir(tasks).unwrap().map(|entry| entry.unwrap());
    let found = folders.find(|entry| entry.file_name().to_string_lossy().starts_with(&prefix));
    let data = fs::read_to_string(found.unwrap().path().join("task.json")).unwrap();
    serde_json::from_str(&data).unwrap()
}

/// `WEB-12` split into two parts and then revised.
fn split_and_revised() -> Fixture {
    let fixture = task_fixture();
    put(&fixture, "intent.md", &approved(&intent()));
    let parts = [(2, "Ekspor data", None), (3, "Impor data", None)];
    assert_eq!(split_into(&fixture, &parts).len(), 2);
    let revise = [
        "task",
        "command",
        "--from-skill",
        "--revise-target",
        "intent",
    ];
    let (exit, value) = fixture.json(&revise, "revise WEB-12 lebih kecil\n");
    assert_eq!(exit, 0, "{value}");
    fixture
}

// req: FR-BRD-011 AC 4
#[test]
fn numbers_a_new_part_after_those_of_the_revision_before() {
    let fixture = split_and_revised();

    let created = split_into(&fixture, &[(2, "Arsip data", None)]);

    assert_eq!(created.len(), 1, "{created:?}");
    let data = part_data(&fixture, &created[0]["task"]);
    assert_eq!(data["splitIndex"], 4, "{data}");
}

// req: FR-BRD-011 AC 5
#[test]
fn creates_only_the_part_that_no_earlier_one_describes() {
    let fixture = split_and_revised();

    let parts = [(2, "Ekspor   data", None), (3, "Arsip data", None)];
    let created = split_into(&fixture, &parts);

    let titles: Vec<&Value> = created.iter().map(|task| &task["title"]).collect();
    assert_eq!(titles, [&json!("Arsip data")]);
}

/// `WEB-9` asks for the export, and no split made it.
fn with_an_export_task() -> Fixture {
    let fixture = task_fixture();
    let data = read(&fixture, "task.json");
    let folder = "../09-perbaiki-ekspor-csv";
    put(
        &fixture,
        &format!("{folder}/request.md"),
        "Perbaiki ekspor CSV\n",
    );
    put(&fixture, &format!("{folder}/task.json"), &data);
    fixture
}

// req: FR-BRD-011 AC 7
#[test]
fn lets_a_task_that_exists_stand_for_its_part() {
    let fixture = with_an_export_task();

    let parts = [(2, "Perbaiki ekspor CSV", None), (3, "Arsip data", Some(2))];
    let created = split_into(&fixture, &parts);

    let titles: Vec<&Value> = created.iter().map(|task| &task["title"]).collect();
    assert_eq!(titles, [&json!("Arsip data")]);
    assert_eq!(created[0]["after"], json!(["WEB-9"]));
}

// req: FR-BRD-011 AC 8
#[test]
fn stops_at_a_part_that_a_cancelled_task_describes() {
    let fixture = with_an_export_task();
    put(
        &fixture,
        "../09-perbaiki-ekspor-csv/cancel.md",
        "# Cancel\n",
    );
    let parts = report(&[(2, "Arsip data", None), (3, "Perbaiki ekspor CSV", Some(2))]);

    let (exit, value) = factory(&fixture, "split", &parts);

    assert_eq!(key(&value), "task-exists", "{exit}: {value}");
    assert_ne!(exit, 0, "{value}");
    let shown = message(&value);
    for part in ["WEB-9", "perbaiki-ekspor-csv"] {
        assert!(shown.contains(part), "{shown}");
    }
    let tasks = fixture.home().join("projects/web/tasks");
    let slugs: Vec<String> = fs::read_dir(tasks)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(slugs.len(), 3, "{slugs:?}");
    assert!(
        slugs.iter().any(|slug| slug.ends_with("-arsip-data")),
        "{slugs:?}"
    );
}
