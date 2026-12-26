use super::super::testing::{fixture, refusal};
use crate::actions::Refusal;
use crate::home::Event;
use crate::stage::tests::Folder;

const FIRST: &str = "# Time limit: Add a contact page\n\n## 2026-12-05T10:00:00Z\nFrom: 30m\n\
    To: 45m\nReason: the data migration is larger\n";

/// A task of risk `low` with its approved spec; its limit is 30 minutes.
fn low_risk() -> Folder {
    let folder = Folder::spec_approved();
    let intent = String::from_utf8(folder.0.files["intent.md"].clone().unwrap()).unwrap();
    let risk = intent
        .lines()
        .find(|line| line.starts_with("Risk: "))
        .unwrap();
    let intent = intent.replacen(risk, "Risk: low", 1);
    folder.with("intent.md", intent)
}

// req: FR-ART-024 AC 1
#[test]
fn records_the_old_limit_the_new_one_and_the_reason() {
    let task = fixture(low_risk());
    task.actions()
        .change_time_limit(&task.task, None, "45m", " the data\nmigration is larger ")
        .unwrap();
    assert_eq!(task.read("time-limit.md"), FIRST);
    assert!(task.history().entries.iter().any(|entry| entry.event
        == Event::TimeLimitChanged {
            from_minutes: 30,
            to_minutes: 45
        }));
}

// req: FR-ART-024 AC 2
#[test]
fn keeps_the_first_entry_and_refuses_a_change_without_a_reason() {
    let task = fixture(low_risk().with("time-limit.md", FIRST));
    let actions = task.actions();
    let before = task.tree();
    let refused = refusal(actions.change_time_limit(&task.task, None, "1h", " \n"));
    assert_eq!(refused.key().name(), "time-limit-reason-missing");
    assert_eq!(task.tree(), before);

    actions
        .change_time_limit(&task.task, None, "1h", "more work")
        .unwrap();
    let second = "\n## 2026-12-05T10:00:00Z\nFrom: 45m\nTo: 1h\nReason: more work\n";
    assert_eq!(task.read("time-limit.md"), format!("{FIRST}{second}"));
}

#[test]
fn writes_nothing_for_a_limit_that_the_task_cannot_take() {
    let cases = [
        (low_risk(), "soon", "artifact-invalid"),
        // Above the maximum of the project.
        (low_risk(), "5h", "action-not-allowed"),
        // No limit before the intent is approved.
        (Folder::new(), "45m", "action-not-allowed"),
        (low_risk().with("cancel.md", "x\n"), "45m", "task-closed"),
    ];
    for (folder, to, key) in cases {
        let task = fixture(folder);
        let before = task.tree();
        let refused = refusal(
            task.actions()
                .change_time_limit(&task.task, None, to, "why"),
        );
        assert_eq!(refused.key().name(), key, "{to}");
        if let Refusal::Violations(found) = &refused {
            assert_eq!(found[0].key.name(), "time-limit-invalid");
        }
        assert_eq!(task.tree(), before, "{to}");
    }
    // The limit that the task has is no change.
    let task = fixture(low_risk());
    task.actions()
        .change_time_limit(&task.task, None, "30m", "why")
        .unwrap();
    assert!(!task.has("time-limit.md"));
}

#[test]
fn starts_from_the_limit_of_the_risk_of_the_intent() {
    for (risk, from) in [("medium", "60m"), ("high", "120m")] {
        let folder = low_risk();
        let intent = String::from_utf8(folder.0.files["intent.md"].clone().unwrap()).unwrap();
        let intent = intent.replacen("Risk: low", &format!("Risk: {risk}"), 1);
        let task = fixture(folder.with("intent.md", intent));
        task.actions()
            // The maximum itself is still allowed.
            .change_time_limit(&task.task, None, "4h", "more work")
            .unwrap();
        let written = task.read("time-limit.md");
        assert!(written.contains(&format!("\nFrom: {from}\n")), "{written}");
    }
}

#[test]
fn changes_no_limit_of_a_project_that_cannot_be_read() {
    let task = fixture(low_risk());
    let file = task.home.project_folder("web").join("project.json");
    std::fs::write(file, "{").unwrap();
    let before = task.tree();
    let refused = refusal(
        task.actions()
            .change_time_limit(&task.task, None, "45m", "why"),
    );
    assert!(matches!(refused, Refusal::Unreadable { .. }), "{refused:?}");
    assert_eq!(task.tree(), before);
}

#[test]
fn starts_from_no_limit_while_the_intent_is_a_draft() {
    let intent = String::from_utf8(low_risk().0.files["intent.md"].clone().unwrap()).unwrap();
    let draft = intent.replace("approved by argani on 2026-12-04", "draft");
    assert_ne!(draft, intent);
    let task = fixture(low_risk().with("intent.md", draft));
    let refused = refusal(
        task.actions()
            .change_time_limit(&task.task, None, "45m", "why"),
    );
    assert!(matches!(refused, Refusal::NotAllowed { .. }), "{refused:?}");
}

#[test]
fn records_a_change_that_a_stop_left_without_its_file_only_once() {
    let task = fixture(low_risk());
    let actions = task.actions();
    actions
        .change_time_limit(&task.task, None, "45m", "why")
        .unwrap();
    std::fs::remove_file(task.task.folder.join("time-limit.md")).unwrap();
    actions
        .change_time_limit(&task.task, None, "45m", "why")
        .unwrap();
    let changes = task
        .history()
        .entries
        .iter()
        .filter(|entry| matches!(entry.event, Event::TimeLimitChanged { .. }))
        .count();
    assert_eq!(changes, 1);
}
