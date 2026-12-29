//! The board over whole Argani homes on disk.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use argani_messages::Language;
use serde_json::{Value, json};

use super::*;
use crate::home::testing::{directory, home, register, tree};
use crate::home::{ArganiHome, Timestamp};
use crate::stage::tests::{
    Folder, QUESTION, SECOND_QUESTION, asked, decision, handover, human_round, intent_with,
    returned, spec, verification, visit,
};

/// A time of the fixtures, which all happen on 2026-12-04.
fn at(time: &str) -> SystemTime {
    Timestamp::parse(&format!("2026-12-04T{time}Z"))
        .unwrap()
        .time()
}

const NOW: &str = "12:00:00";

struct Fixture {
    folder: tempfile::TempDir,
    home: ArganiHome,
}

impl Fixture {
    /// Projects `api` and `web`, the second related to the first.
    fn new() -> Self {
        let (folder, home) = home();
        home.ensure().unwrap();
        let api = directory(folder.path(), "api");
        register(&home, "api", "API", &api, json!({})).unwrap();
        let web = directory(folder.path(), "web");
        let related = json!({"relatedProjects": ["api"], "workingPaths": ["/work/web-*"]});
        register(&home, "web", "WEB", &web, related).unwrap();
        Self { folder, home }
    }

    fn task_folder(&self, project: &str, name: &str) -> PathBuf {
        self.home.tasks_folder(project).join(name)
    }

    fn write(&self, project: &str, name: &str, file: &str, content: &[u8]) {
        let path = self.task_folder(project, name).join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn task(&self, project: &str, name: &str, files: &Folder) {
        for (file, content) in &files.0.files {
            self.write(project, name, file, content.as_deref().unwrap_or_default());
        }
        self.data(project, name, json!({}));
    }

    fn history(&self, project: &str, name: &str, lines: &[Value]) {
        let content: String = lines.iter().map(|line| format!("{line}\n")).collect();
        self.write(project, name, "history.jsonl", content.as_bytes());
    }

    fn data(&self, project: &str, name: &str, changes: Value) {
        let mut data = json!({
            "schemaVersion": 1, "createdAt": "2026-12-04T09:00:00.000Z",
            "workingDirectory": "/work/web", "projectRoot": "/work/web", "continues": null,
            "continuesEdited": false, "splitFrom": null, "splitIndex": null, "splitReason": null,
            "after": [],
        });
        let changes = changes.as_object().unwrap().clone();
        data.as_object_mut().unwrap().extend(changes);
        self.write(project, name, "task.json", data.to_string().as_bytes());
    }

    fn board(&self) -> Board {
        compute(&self.home, at(NOW), Language::En).unwrap()
    }

    fn found(&self, code: &str) -> Task {
        let projects = self.board().projects;
        let mut tasks = projects.into_iter().flat_map(|project| project.tasks);
        tasks
            .find(|task| task.code.as_deref() == Some(code))
            .unwrap()
    }
}

/// The returns of `gate` up to `number`.
fn returns(files: Folder, gate: &str, number: u32) -> Folder {
    (1..=number).fold(files, |files, each| {
        files.with(&format!("returns/{gate}-{each}.md"), returned(gate, each))
    })
}

fn done() -> Folder {
    Folder::clean()
        .with("decision.md", decision("APPROVE", 1))
        .with("handover.md", handover(1))
}

fn stage_entry(time: &str, stage: &str, column: &str) -> Value {
    json!({"ts": format!("2026-12-04T{time}.000Z"), "kind": "stage", "stage": stage,
        "column": column, "reason": null})
}

fn done_entry(time: &str) -> Value {
    stage_entry(time, "done", "Done")
}

/// One task for each column, and a cancelled one.
fn every_column() -> [(&'static str, Folder); 8] {
    [
        ("01-intake", Folder::new()),
        ("02-spec", Folder::intent_approved()),
        ("03-build", Folder::spec_approved()),
        ("04-review", Folder::built(&[])),
        ("05-approve", Folder::clean()),
        (
            "06-human",
            Folder::new()
                .with("intent.md", intent_with("draft", "", QUESTION))
                .visits(&[visit(
                    1,
                    "agent-question",
                    None,
                    "intent.md",
                    &asked(QUESTION, false),
                )]),
        ),
        ("07-done", done()),
        (
            "08-cancelled",
            Folder::new().with("cancel.md", "# Cancelled: a\n"),
        ),
    ]
}

// req: FR-BRD-017 AC 4
#[test]
fn shows_every_task_once_in_the_column_of_its_derived_stage() {
    let fixture = Fixture::new();
    for project in ["api", "web"] {
        for (name, files) in every_column() {
            fixture.task(project, name, &files);
        }
    }

    let board = fixture.board();

    assert_eq!(board.columns.len(), 7);
    let names: Vec<&str> = board.projects.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(names, ["api", "web"]);
    for project in &board.projects {
        let found: Vec<_> = project
            .tasks
            .iter()
            .map(|task| (task.number.unwrap(), task.stage, task.column))
            .collect();
        let expected: Vec<_> = every_column()
            .into_iter()
            .zip(1..)
            .map(|((_, files), number)| {
                let stage = files.stage();
                (number, stage.name(), stage.column().name())
            })
            .collect();
        assert_eq!(found, expected);
        for column in board.columns {
            assert!(
                found.iter().any(|(_, _, found)| *found == column),
                "{column}"
            );
        }
    }
    let web = &board.projects[1];
    assert_eq!(web.prefix.as_deref(), Some("WEB"));
    assert_eq!(web.related_projects, ["api"]);
    assert_eq!(web.working_paths, ["/work/web-*"]);
    assert_eq!((web.error.clone(), web.warnings.len()), (None, 0));
    let cancelled = &web.tasks[7];
    assert!(cancelled.cancelled && !cancelled.counted_in_metrics);
    assert_eq!(
        (cancelled.reason.clone(), cancelled.questions.len()),
        (None, 0)
    );
    assert_eq!(web.tasks[0].title, "Add a contact page");
    assert_eq!(web.tasks[0].slug, "intake");
    assert_eq!(web.tasks[0].code.as_deref(), Some("WEB-1"));
}

// req: FR-BRD-018 AC 1
#[test]
fn shows_the_derived_stage_of_every_kind_of_task() {
    let fixture = Fixture::new();
    let draft_intent = Folder::new().with("intent.md", intent_with("draft", "", "None"));
    let draft_spec = Folder::intent_approved()
        .with("spec.md", spec("draft"))
        .with("verification.md", verification());
    let approved = Folder::clean().with("decision.md", decision("APPROVE", 1));
    let found_problem = Folder::built(&[]).reviewed(1, "CHANGES", "PASS");
    let more = [
        returns(Folder::intent_approved(), "intent", 1),
        draft_intent,
        returns(Folder::spec_approved(), "spec", 1),
        draft_spec,
        found_problem.clone(),
        found_problem.checked(1),
        approved,
        Folder::new().without("request.md").with("plan.md", "x"),
    ];
    let all: Vec<Folder> = every_column()
        .into_iter()
        .map(|(_, files)| files)
        .chain(more)
        .collect();
    for (number, files) in (1..).zip(&all) {
        let name = format!("{number:02}-a");
        fixture.task("web", &name, files);
        // A history that says otherwise than the folder never wins.
        let (stage, column) = match files.stage().name() {
            "done" => ("needs-intake", "Intake"),
            _ => ("done", "Done"),
        };
        fixture.history("web", &name, &[stage_entry("09:00:00", stage, column)]);
    }

    let tasks = fixture.board().projects.remove(1).tasks;

    let found: Vec<_> = tasks.iter().map(|task| task.stage).collect();
    let derived: Vec<_> = all.iter().map(|files| files.stage().name()).collect();
    assert_eq!(found, derived);
    let kinds: std::collections::BTreeSet<_> = found.into_iter().collect();
    assert_eq!(kinds.len(), 16, "{kinds:?}");
}

// req: FR-BRD-017 AC 1
#[test]
fn gives_a_waiting_task_its_reason_and_its_questions() {
    let fixture = Fixture::new();
    let three = [
        QUESTION,
        "Question: c?\nContext: d.\nChoice: single\n1. x\n2. y",
        "Question: e?\nmore\nContext: f.\nmore.\n```\nChoice: z\n```",
    ]
    .join("\n\n");
    for (name, questions) in [("01-one", QUESTION), ("02-three", &three)] {
        let entry = visit(1, "agent-question", Some(2), "build.md", questions);
        fixture.task("web", name, &Folder::new().visits(&[entry]));
    }

    let one = fixture.found("WEB-1");
    let three = fixture.found("WEB-2");

    assert_eq!(one.reason.as_deref(), Some("agent-question"));
    assert_eq!((one.visit, one.round), (Some(1), Some(2)));
    let texts = |task: &Task| {
        task.questions
            .iter()
            .map(|question| question.text.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(texts(&one), ["a?"]);
    assert_eq!(three.reason.as_deref(), Some("agent-question"));
    assert_eq!(texts(&three), ["a?", "c?", "e?\nmore"]);
    let second = &three.questions[1];
    assert_eq!(second.choice.as_deref(), Some("single"));
    assert_eq!(second.options, ["x", "y"]);
    assert_eq!(three.questions[2].context, "f.\nmore.\n```\nChoice: z\n```");
    assert_eq!(three.questions[2].choice, None);
}

// req: FR-BRD-017 AC 3
#[test]
fn asks_what_the_sync_action_will_write_and_changes_nothing() {
    let fixture = Fixture::new();
    fixture.task("web", "01-rounds", &Folder::second_round("CHANGES", "PASS"));
    let before = tree(fixture.folder.path());

    let task = fixture.found("WEB-1");

    assert_eq!(task.reason.as_deref(), Some("review-rounds-used-up"));
    assert_eq!((task.visit, task.round), (None, Some(2)));
    assert_eq!(task.questions.len(), 1);
    assert!(
        task.questions[0]
            .text
            .starts_with("Round 2 still has findings")
    );
    assert!(task.questions[0].context.contains("CANCEL"));
    assert_eq!(tree(fixture.folder.path()), before);
}

#[test]
fn words_every_pending_entry() {
    let fixture = Fixture::new();
    let drift = Folder::second_round("PASS", "PASS")
        .noted(2)
        .drifted(3)
        .reviewed(3, "CHANGES", "PASS");
    fixture.task("web", "01-drift", &drift);
    let repeated = Folder::second_round("PASS", "PASS")
        .drifted(3)
        .reviewed(3, "PASS", "PASS")
        .drifted(4);
    fixture.task("web", "02-repeated", &repeated);
    fixture.task("web", "03-human", &human_round());
    let intent_returns = returns(Folder::intent_approved(), "intent", 3);
    fixture.task("web", "04-returned", &intent_returns);
    let spec_returns = returns(Folder::spec_approved(), "spec", 11);
    fixture.task("web", "05-returned-spec", &spec_returns);
    let asking = Folder::new().with(
        "intent.md",
        intent_with("draft", "", &format!("{QUESTION}\n\n{SECOND_QUESTION}")),
    );
    fixture.task("web", "06-asking", &asking);

    let drift = fixture.found("WEB-1");
    assert_eq!(drift.reason.as_deref(), Some("change-outside-task"));
    assert!(drift.questions[0].text.contains("in round 3"));
    let repeated = fixture.found("WEB-2");
    assert_eq!(
        repeated.reason.as_deref(),
        Some("repeated-change-outside-task")
    );
    assert!(repeated.questions[0].text.contains("drift round 3"));
    let human = fixture.found("WEB-3");
    assert_eq!(human.reason.as_deref(), Some("human-action-needed"));
    assert!(human.questions[0].context.contains("(privileged-access)"));
    let criterion = &human.questions[0].criteria[0];
    assert_eq!(criterion.ac, "AC-2");
    assert_eq!(criterion.claim, "Halaman kontak memakai tata letak situs");
    assert!(criterion.steps.starts_with("jalankan"));
    assert!(criterion.observable.starts_with("/health"));
    assert!(criterion.fails_when.starts_with("/health"));
    let returned = fixture.found("WEB-4");
    assert_eq!(returned.reason.as_deref(), Some("returns-used-up"));
    assert!(returned.questions[0].text.contains("3rd time"));
    assert!(returned.questions[0].text.contains("intake change?"));
    let spec = fixture.found("WEB-5");
    assert!(spec.questions[0].text.contains("11th time"));
    assert!(
        spec.questions[0]
            .text
            .contains("builder agent returned spec.md")
    );
    let asking = fixture.found("WEB-6");
    assert_eq!(asking.questions.len(), 2);
    assert_eq!(asking.questions[1].context, "d.");
    // The entry is written in the language of the request.
    fixture.data("web", "04-returned", json!({"requestLanguage": "id"}));
    assert!(fixture.found("WEB-4").questions[0].text.contains("ke-3"));
    fixture.data("web", "03-human", json!({"requestLanguage": "fr"}));
    assert!(fixture.found("WEB-3").questions[0].text.starts_with("Run "));
    fixture.data("web", "03-human", json!({"requestLanguage": "id-ID"}));
    assert!(
        fixture.found("WEB-3").questions[0]
            .text
            .starts_with("Jalankan")
    );
    // The language that the project names goes before it.
    let path = fixture.home.project_file("web");
    let mut project: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    project["language"] = json!("english");
    fs::write(&path, project.to_string()).unwrap();
    assert!(fixture.found("WEB-3").questions[0].text.starts_with("Run "));
}

#[test]
fn words_an_open_human_action_entry_and_ordinals() {
    let fixture = Fixture::new();
    let block = "Question: a?\nContext: b.\nAC-4: it works\nSteps: run it\nObservable: ok\n\
        Fails when: not ok";
    let entry = visit(1, "human-action-needed", Some(1), "verification.md", block);
    fixture.task("web", "01-open", &Folder::new().visits(&[entry]));
    for (name, number) in [("02-second", 22), ("03-third", 23), ("04-first", 21)] {
        let files = returns(Folder::intent_approved(), "intent", number);
        fixture.task("web", name, &files);
    }

    let open = fixture.found("WEB-1");

    assert_eq!(open.questions[0].criteria[0].ac, "AC-4");
    assert_eq!(open.questions[0].criteria[0].fails_when, "not ok");
    assert_eq!(open.questions[0].context, "b.");
    for (code, ordinal) in [("WEB-2", "22nd"), ("WEB-3", "23rd"), ("WEB-4", "21st")] {
        let question = fixture.found(code).questions.remove(0);
        assert!(question.text.contains(ordinal), "{}", question.text);
    }
}

#[test]
fn keeps_a_broken_task_on_the_board() {
    let fixture = Fixture::new();
    fixture.write("web", "01-empty", "plan.md", b"x");
    fixture.task("web", "not-a-task", &Folder::new());
    fixture.task("web", "02-fine", &Folder::new());

    let tasks = fixture.board().projects.remove(1).tasks;

    let found: Vec<_> = tasks
        .iter()
        .map(|task| (task.number, task.stage, task.reason.as_deref()))
        .collect();
    assert_eq!(
        found,
        [
            (Some(1), "error", Some("task-unreadable")),
            (Some(2), "needs-intake", None),
            (None, "error", Some("task-unreadable")),
        ]
    );
    assert_eq!(tasks[0].questions.len(), 1);
    assert!(tasks[0].questions[0].text.contains("request.md"));
    assert!(tasks[2].questions[0].context.contains("<nn>-<slug>"));
    assert_eq!((tasks[2].code.clone(), tasks[2].slug.as_str()), (None, ""));
}

// req: FR-BRD-017 AC 2
// req: FR-BRD-017 AC 5
#[test]
fn shows_how_a_task_was_handed_over() {
    let fixture = Fixture::new();
    let steps = "# Handover: a\n\nRound: 1\nMethod: steps\nVia: argani\n\
        Link: https://example.test/mr/11\n\n## merge-request\n\
        By: argani\nResult: done\nLink: https://example.test/mr/12\n\n## merge\nBy: human\n\
        Result: not run by argani\n\nCompleted: 2026-12-04T10:00:00Z\n";
    fixture.task("web", "01-steps", &done().with("handover.md", steps));
    let human = "# Handover: a\n\nRound: 1\nMethod: human\nVia: cli\n\
        Link: https://example.test/mr/13\n~~~text\nmerged by the team\n~~~\n\n\
        Completed: 2026-12-04T10:00:00Z\n";
    fixture.task("web", "02-human", &done().with("handover.md", human));
    fixture.task(
        "web",
        "03-partial",
        &done().with("handover.md", "Round: 1\n## push\nResult: done\n"),
    );

    let steps = fixture.found("WEB-1").handover.unwrap();
    let human = fixture.found("WEB-2").handover.unwrap();
    let partial = fixture.found("WEB-3").handover.unwrap();

    assert!(steps.completed);
    assert_eq!(
        steps.steps[0].link.as_deref(),
        Some("https://example.test/mr/12")
    );
    assert_eq!(steps.steps[1].result.as_deref(), Some("not run by argani"));
    assert_eq!((steps.link, steps.note), (None, None));
    assert_eq!(human.method.as_deref(), Some("human"));
    assert_eq!(human.link.as_deref(), Some("https://example.test/mr/13"));
    assert_eq!(human.note.as_deref(), Some("merged by the team"));
    assert!(!partial.completed);
    assert_eq!(partial.steps.len(), 1);
}

// req: FR-BRD-017 AC 6
#[test]
fn shows_the_notices_and_history_of_the_task() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &Folder::new());
    let notice = json!({"ts": "2026-12-04T09:20:00.000Z", "kind": "notice",
        "key": "human-action-notice", "criteria": ["AC-3"]});
    fixture.history(
        "web",
        "01-a",
        &[stage_entry("09:00:00", "needs-intake", "Intake"), notice],
    );

    let task = fixture.found("WEB-1");

    let found = serde_json::to_value(&task).unwrap();
    assert_eq!(
        found["notices"],
        json!([{"ts": "2026-12-04T09:20:00.000Z", "key": "human-action-notice",
            "criteria": ["AC-3"]}])
    );
    assert_eq!(
        found["history"],
        json!([{"ts": "2026-12-04T09:00:00.000Z", "stage": "needs-intake", "column": "Intake",
            "reason": null}])
    );
}

fn run(run: u32, outcome: &str, total: Option<u64>) -> Value {
    let tokens = total.map(|total| {
        json!({"input": total, "output": 0, "cacheCreation": 0, "cacheRead": 0, "total": total})
    });
    let duration = (outcome == "ended").then_some(1000);
    json!({"ts": "2026-12-04T09:00:00.000Z", "kind": "run", "run": run, "role": "builder",
        "agent": "argani:builder", "mode": null, "paths": null, "scope": null, "criteria": null,
        "stage": "needs-build", "round": null, "revision": 0, "model": null,
        "startedAt": "2026-12-04T09:00:00.000Z", "session": "s", "endedAt": null,
        "durationMs": duration, "tokens": tokens, "outcome": outcome, "invocationFailed": false})
}

// req: FR-BRD-019 AC 5
#[test]
fn counts_the_agent_runs_and_their_tokens() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &Folder::new());
    let failed = json!({"ts": "2026-12-04T09:00:00.000Z", "kind": "run-result", "run": 1,
        "result": "failed", "violations": []});
    fixture.history(
        "web",
        "01-a",
        &[
            run(1, "ended", Some(100)),
            run(2, "ended", None),
            run(3, "abandoned", None),
            failed,
            json!({"ts": "2026-12-04T09:00:00.000Z", "kind": "run-result", "run": 2,
                "result": "passed", "violations": []}),
        ],
    );
    fixture.task("web", "02-b", &Folder::new());
    fixture.history("web", "02-b", &[run(1, "ended", None)]);
    fixture.task("web", "03-c", &Folder::new());
    fixture.history(
        "web",
        "03-c",
        &[run(1, "ended", Some(1)), run(2, "abandoned", Some(2))],
    );

    let metrics = fixture.found("WEB-1").metrics;

    assert_eq!((metrics.agent_runs, metrics.agent_failed_runs), (2, 1));
    assert_eq!(metrics.tokens.map(|tokens| tokens.total), Some(100));
    assert_eq!(metrics.agent_milliseconds, 2000);
    assert_eq!(fixture.found("WEB-2").metrics.tokens, None);
    let total = fixture.found("WEB-3").metrics.tokens;
    assert_eq!(total.map(|tokens| tokens.total), Some(3));
}

// req: FR-BRD-019 AC 1
// req: FR-BRD-019 AC 2
// req: FR-BRD-019 AC 3
#[test]
fn measures_visits_criteria_and_time() {
    let fixture = Fixture::new();
    let answered = visit(
        1,
        "agent-question",
        None,
        "intent.md",
        &asked(QUESTION, true),
    );
    let five: String = (1..=5).map(|n| format!("{n}. [ ] c{n}\n")).collect();
    let intent = format!("# Intent: a\n\nRisk: low\n\n## Acceptance criteria\n{five}");
    let files = done().visits(&[answered]).with("intent.md", intent);
    fixture.task("web", "01-a", &files);
    fixture.history(
        "web",
        "01-a",
        &[
            stage_entry("09:00:00", "needs-intake", "Intake"),
            stage_entry("09:10:00", "needs-human", "Needs human"),
            stage_entry("09:30:00", "needs-spec", "Spec"),
            done_entry("10:00:00"),
        ],
    );
    let cancelled = Folder::new().with("cancel.md", "# Cancelled: a\n");
    fixture.task("web", "02-b", &cancelled);
    fixture.history(
        "web",
        "02-b",
        &[stage_entry("11:00:00", "needs-intake", "Intake")],
    );

    fixture.task("web", "03-reopened", &Folder::new());
    fixture.history(
        "web",
        "03-reopened",
        &[
            done_entry("09:00:00"),
            stage_entry("10:00:00", "needs-build", "Build"),
        ],
    );

    let task = fixture.found("WEB-1");
    let cancelled = fixture.found("WEB-2");
    let reopened = fixture.found("WEB-3");

    assert_eq!(reopened.metrics.active_milliseconds, 2 * 3_600_000);
    assert_eq!(task.metrics.needs_human_count, 1);
    // 2026-12-03 10:15 to 11:00.
    assert_eq!(task.metrics.needs_human_milliseconds, 45 * 60 * 1000);
    assert_eq!(
        task.metrics.needs_human_by_reason,
        BTreeMap::from([("agent-question".to_owned(), 1)])
    );
    assert_eq!(task.metrics.acceptance_criteria, Some(5));
    assert_eq!(task.metrics.review_rounds, 1);
    assert_eq!(task.metrics.active_milliseconds, 40 * 60 * 1000);
    let durations: Vec<u64> = task.durations.iter().map(|d| d.milliseconds).collect();
    assert_eq!(durations, [600_000, 1_200_000, 1_800_000, 0]);
    assert!(task.counted_in_metrics);
    assert_eq!(cancelled.column, "Done");
    assert!(cancelled.cancelled && !cancelled.counted_in_metrics);
    // The last entry runs until now.
    assert_eq!(cancelled.durations[0].milliseconds, 3_600_000);
    assert_eq!(cancelled.metrics.acceptance_criteria, None);
}

// req: FR-BRD-019 AC 4
#[test]
fn counts_the_visits_and_rounds_of_archived_revisions() {
    let fixture = Fixture::new();
    let open = visit(1, "agent-question", None, "intent.md", QUESTION);
    let archived = format!("{open}Superseded: revision 1\n");
    let files = Folder::new()
        .with("revisions/1/needs-human.md", archived)
        .with(
            "revisions/1/revise-note.md",
            "# Revision 1: a\n\nTarget: spec\nDate: 2026-12-03T10:45:00Z\n",
        )
        .with("revisions/1/review/round-2/checklists.md", "x")
        .with("revisions/1/review/round-10/checklists.md", "x")
        .with("notes/review/round-9/a.md", "x")
        .visits(&[visit(1, "agent-failed", None, "argani", QUESTION).replace("10:15", "bad")]);
    fixture.task("web", "01-a", &files);

    let task = fixture.found("WEB-1");

    assert_eq!(task.metrics.needs_human_count, 2);
    assert_eq!(task.metrics.needs_human_milliseconds, 30 * 60 * 1000);
    assert_eq!(task.metrics.review_rounds, 10);
    assert_eq!(task.warnings.len(), 1);
    assert_eq!(task.warnings[0].key, "needs-human-time-invalid");
}

fn link(code: &str, kind: &str) -> Value {
    json!({"continues": {"code": code, "kind": kind, "detectedBy": "human", "reason": null}})
}

#[test]
fn links_the_tasks_of_a_project() {
    let fixture = Fixture::new();
    fixture.task("web", "01-origin", &done());
    fixture.task("web", "02-fix", &Folder::new());
    fixture.data("web", "02-fix", link("WEB-1", "fix"));
    let cancelled = Folder::new().with("cancel.md", "x");
    fixture.task("web", "03-follow", &cancelled);
    fixture.data("web", "03-follow", link("WEB-1", "follow-up"));
    fixture.task("web", "04-part", &Folder::new());
    let part = json!({"splitFrom": "WEB-1", "splitIndex": 2, "splitReason": "ac-limit",
        "after": ["WEB-1", "WEB-2", "WEB-99"]});
    fixture.data("web", "04-part", part);
    fixture.task("web", "05-gone", &Folder::new());
    let mut gone = link("WEB-77", "fix");
    gone["splitFrom"] = json!("WEB-78");
    fixture.data("web", "05-gone", gone);

    let origin = fixture.found("WEB-1");
    let fix = fixture.found("WEB-2");
    let part = serde_json::to_value(fixture.found("WEB-4")).unwrap();
    let gone = fixture.found("WEB-5");

    let continued: Vec<_> = origin
        .continued_by
        .iter()
        .map(|link| (link.code.as_str(), link.cancelled))
        .collect();
    assert_eq!(continued, [("WEB-2", false), ("WEB-3", true)]);
    assert_eq!(
        (origin.metrics.fix_tasks, origin.metrics.follow_up_tasks),
        (1, 0)
    );
    assert_eq!(origin.split_into, ["WEB-4"]);
    assert!(!fix.continues.unwrap().missing);
    assert_eq!(
        part["splitFrom"],
        json!({"code": "WEB-1", "missing": false})
    );
    assert_eq!(part["splitReason"], "ac-limit");
    assert_eq!(part["splitIndex"], 2);
    assert_eq!(
        part["after"],
        json!([{"code": "WEB-1", "done": true, "missing": false},
            {"code": "WEB-2", "done": false, "missing": false},
            {"code": "WEB-99", "done": false, "missing": true}])
    );
    assert!(gone.continues.unwrap().missing);
    assert!(gone.split_from.unwrap().missing);
}

fn running(scope: &str, revision: u32) -> Value {
    json!({"run": 2, "role": "reviewer", "scope": scope, "criteria": null,
        "agent": "argani:reviewer", "mode": null, "paths": null, "model": null,
        "stage": "needs-review", "round": 1, "revision": revision,
        "startedAt": "2026-12-04T11:57:00.000Z", "returnCount": 1, "write": []})
}

fn claim(last_activity: &str, running: &[Value]) -> Value {
    json!({"schemaVersion": 1, "session": "s", "agentSession": "a",
        "claimedAt": "2026-12-04T09:00:00.000Z",
        "lastActivityAt": format!("2026-12-04T{last_activity}.000Z"), "hookCheckedAt": null,
        "waiting": true, "waitUntil": "2026-12-04T13:00:00.000Z", "runningAgents": running})
}

fn write_claim(fixture: &Fixture, number: u64, content: &str) {
    let path = fixture.home.claim_file("web", number);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

// req: FR-BRD-026 AC 1
#[test]
fn shows_each_scope_of_the_last_round() {
    let fixture = Fixture::new();
    let found = "CHANGES\n- [Important] a:1 - What: x Why: y Fix: z\n\
        - [Important] a:2 - What: x Why: y Fix: z\n- [Nit] a:3 - What: x Why: y Fix: z\n\
        === END OF REVIEW ===\n";
    let files = Folder::built(&[])
        .opened(1)
        .with(
            "review/round-1/checklists.md",
            "# Checklists: round 1\n- code\n- ux\n- security\n",
        )
        .with("review/round-1/review-code.md", found);
    fixture.task("web", "01-a", &files);
    let mut record = run(1, "ended", None);
    record["role"] = json!("reviewer");
    record["scope"] = json!("code");
    record["round"] = json!(1);
    let mut earlier = record.clone();
    earlier["startedAt"] = json!("2026-12-04T08:00:00.000Z");
    let mut other_round = record.clone();
    other_round["round"] = json!(2);
    other_round["startedAt"] = json!("2026-12-04T10:00:00.000Z");
    fixture.history("web", "01-a", &[earlier, record, other_round]);
    let mut other = running("security", 0);
    other["round"] = json!(2);
    let agents = [running("ux", 0), running("security", 9), other];
    write_claim(&fixture, 1, &claim("11:59:59", &agents).to_string());

    let review = serde_json::to_value(fixture.found("WEB-1").review).unwrap();

    let scope = |scope: &str, status: &str| {
        json!({"scope": scope, "reviewer": "argani:reviewer", "status": status,
            "startedAt": null, "runningMilliseconds": null, "verdict": null, "important": null,
            "nit": null})
    };
    let mut code = scope("code", "done");
    code["startedAt"] = json!("2026-12-04T09:00:00.000Z");
    code["verdict"] = json!("CHANGES");
    code["important"] = json!(2);
    code["nit"] = json!(1);
    let mut ux = scope("ux", "running");
    ux["startedAt"] = json!("2026-12-04T11:57:00.000Z");
    ux["runningMilliseconds"] = json!(180_000);
    assert_eq!(
        review,
        json!({"round": 1, "scopes": [code, ux, scope("security", "waiting")]})
    );
}

// req: FR-BRD-026 AC 2
#[test]
fn keeps_a_review_without_a_lawful_verdict_waiting() {
    let fixture = Fixture::new();
    let files = Folder::built(&[])
        .opened(1)
        .with("review/round-1/review-code.md", "FINE\n");
    fixture.task("web", "01-a", &files);
    // A claim that has lapsed runs nothing.
    write_claim(
        &fixture,
        1,
        &claim("11:00:00", &[running("code", 0)]).to_string(),
    );

    let task = fixture.found("WEB-1");

    let scope = &task.review.unwrap().scopes[0];
    assert_eq!(scope.status, ReviewStatus::Waiting);
    assert_eq!(scope.verdict, None);
    assert_eq!(
        task.warnings,
        [Warning::new(
            "review-file-invalid",
            json!("review/round-1/review-code.md")
        )]
    );
}

#[test]
fn shows_the_claim_as_it_holds_now() {
    let fixture = Fixture::new();
    for (number, name) in (1..).zip(["01-a", "02-b", "03-c", "04-d", "05-e"]) {
        fixture.task("web", name, &Folder::new());
        let content = match number {
            1 => claim("11:59:59", &[]).to_string(),
            2 => claim("13:00:00", &[]).to_string(),
            3 => "{".to_owned(),
            4 => json!({"schemaVersion": 2}).to_string(),
            _ => continue,
        };
        write_claim(&fixture, number, &content);
    }
    let activity = json!({"schemaVersion": 1, "agentSession": "a",
        "at": "2026-12-04T12:00:00.000Z"});
    let path = fixture.home.activity_file("web", 1);
    fs::write(path, activity.to_string()).unwrap();

    let held = fixture.found("WEB-1").claim.unwrap();
    let ahead = fixture.found("WEB-2");

    assert_eq!(held["lastActivityAt"], "2026-12-04T12:00:00.000Z");
    assert_eq!(held["valid"], true);
    assert_eq!(held["waiting"], true);
    assert_eq!(held["waitUntil"], "2026-12-04T13:00:00.000Z");
    let skewed = ahead.claim.unwrap();
    assert_eq!(skewed["valid"], false);
    assert_eq!(skewed["waiting"], false);
    assert_eq!(skewed["waitUntil"], Value::Null);
    let detail = json!({"task": "WEB-2", "at": "2026-12-04T13:00:00.000Z"});
    assert_eq!(ahead.warnings, [Warning::new("claim-clock-skew", detail)]);
    for (code, key) in [
        ("WEB-3", "task-data-invalid"),
        ("WEB-4", "home-schema-newer"),
    ] {
        let task = fixture.found(code);
        assert_eq!(task.claim, None);
        assert!(
            task.warnings.iter().any(|warning| warning.key == key),
            "{code}"
        );
    }
    assert_eq!(fixture.found("WEB-5").claim, None);
}

#[test]
fn shows_the_time_limit_and_its_changes() {
    let fixture = Fixture::new();
    let changed = "# Time limit: a\n\n## 2026-12-04T10:30:00Z\nFrom: 30m\nTo: 45m\n\
        Reason: bigger than thought\n";
    let files = Folder::intent_approved().with("time-limit.md", changed);
    fixture.task("web", "01-a", &files);
    fixture.task("web", "02-b", &Folder::intent_approved());
    fixture.task("web", "03-c", &Folder::new());
    fixture.history(
        "web",
        "02-b",
        &[json!({"ts": "2026-12-04T09:00:00.000Z", "kind": "build-started"})],
    );
    fixture.write("web", "03-c", "history.jsonl", b"{\n");
    let draft_intent = Folder::new().with("intent.md", intent_with("draft", "", "None"));
    fixture.task("web", "04-d", &draft_intent);
    fixture.history("web", "04-d", &[]);

    let changed = fixture.found("WEB-1").time_limit.unwrap();
    let default = fixture.found("WEB-2").time_limit.unwrap();
    let draft = fixture.found("WEB-3");

    assert_eq!(changed.limit_minutes, Some(45));
    assert_eq!(changed.source, Some("time-limit.md"));
    assert_eq!(
        serde_json::to_value(changed.changes).unwrap(),
        json!([{"at": "2026-12-04T10:30:00Z", "from": "30m", "to": "45m",
            "reason": "bigger than thought"}])
    );
    assert_eq!(default.source, Some("default"));
    assert_eq!((default.used_minutes, default.exceeded), (180, true));
    let limit = draft.time_limit.unwrap();
    assert_eq!((limit.limit_minutes, limit.source), (None, None));
    assert!(limit.partial);
    assert_eq!(draft.warnings[0].key, "data-line-skipped");
    let unapproved = fixture.found("WEB-4").time_limit.unwrap();
    assert_eq!((unapproved.limit_minutes, unapproved.source), (None, None));

    let file = fixture.home.project_file("web");
    let project = fs::read_to_string(&file).unwrap();
    let limits = "\"timeLimits\":{\"low\":\"2h\"},\"schemaVersion\"";
    fs::write(&file, project.replacen("\"schemaVersion\"", limits, 1)).unwrap();
    let own = fixture.found("WEB-2").time_limit.unwrap();
    assert_eq!(
        (own.limit_minutes, own.source),
        (Some(120), Some("project"))
    );
}

#[test]
fn warns_about_damaged_data_without_changing_the_stage() {
    let fixture = Fixture::new();
    for name in ["01-a", "02-b", "03-c"] {
        fixture.task("web", name, &Folder::new());
    }
    fixture.write("web", "02-b", "task.json", b"{\"schemaVersion\":9}");
    fixture.write("web", "03-c", "task.json", b"{}");
    fs::create_dir_all(fixture.task_folder("web", "03-c").join("history.jsonl")).unwrap();

    fs::remove_file(fixture.task_folder("web", "01-a").join("task.json")).unwrap();

    let missing = fixture.found("WEB-1");
    let newer = fixture.found("WEB-2");
    let damaged = fixture.found("WEB-3");

    for task in [&missing, &newer, &damaged] {
        assert_eq!(task.stage, "needs-intake");
        assert_eq!(task.working_directory, None);
    }
    assert_eq!(missing.warnings[0].key, "task-data-invalid");
    assert!(missing.warnings[0].detail["fix"].is_string());
    assert_eq!(newer.warnings[0].key, "home-schema-newer");
    let keys: Vec<_> = damaged.warnings.iter().map(|w| w.key).collect();
    assert_eq!(keys, ["task-data-invalid", "task-data-invalid"]);
    assert_eq!(damaged.time_limit, None);
}

#[test]
fn shows_the_rating_in_force() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &done());
    let rated = r#"{"ts":"2026-12-04T09:12:00.000Z","action":"rate","by":"cli","score":55,"label":"needs-fix"}"#;
    let withdrawn = r#"{"ts":"2026-12-04T09:13:00.000Z","action":"withdraw","by":"cli"}"#;
    let write = |content: &str| fixture.write("web", "01-a", "ratings.jsonl", content.as_bytes());

    write(&format!("{withdrawn}\nbroken\n\n{rated}\n"));
    let task = fixture.found("WEB-1");
    assert_eq!(
        task.rating,
        Some(
            json!({"score": 55, "label": "needs-fix", "ratedAt": "2026-12-04T09:12:00.000Z",
            "by": "cli", "entries": 2, "belowThreshold": true})
        )
    );
    assert_eq!(task.warnings[0].key, "data-line-skipped");
    write(&format!("{rated}\n{withdrawn}\n"));
    assert_eq!(fixture.found("WEB-1").rating, None);
    write(&rated.replace("55", "70"));
    assert_eq!(
        fixture.found("WEB-1").rating.unwrap()["belowThreshold"],
        false
    );
}

#[test]
fn shows_projects_with_a_wrong_configuration_and_their_tasks() {
    let fixture = Fixture::new();
    for project in ["api", "web"] {
        fixture.task(project, "01-a", &Folder::new());
    }
    let file = fixture.home.project_file("web");
    let valid = fs::read_to_string(&file).unwrap();
    let typo = valid.replacen("verifyCommand", "verifycommand", 1);
    fs::write(&file, typo).unwrap();
    fs::write(fixture.home.project_file("api"), "{").unwrap();

    let board = fixture.board();

    let [api, web] = &board.projects[..] else {
        panic!("{board:?}");
    };
    let error = web.error.as_ref().unwrap();
    assert_eq!(error.key, "project-config-invalid");
    let unknown = error
        .problems
        .iter()
        .find(|problem| problem.config_key == "verifycommand")
        .unwrap();
    assert!(
        unknown
            .suggestion
            .as_ref()
            .unwrap()
            .contains("verifyCommand")
    );
    assert_eq!(web.tasks[0].stage, "needs-intake");
    assert_eq!(api.error.as_ref().unwrap().key, "project-config-invalid");
    assert_eq!((api.prefix.clone(), api.paths.len()), (None, 0));
    assert_eq!(api.tasks[0].stage, "error");
    assert_eq!(api.tasks[0].code, None);

    let newer = valid.replacen("\"schemaVersion\":1", "\"schemaVersion\":7", 1);
    fs::write(&file, newer).unwrap();
    let web = fixture.board().projects.remove(1);
    let error = web.error.unwrap();
    assert_eq!(error.key, "home-schema-newer");
    assert!(error.problems[0].problem.contains('7'));
}

#[test]
fn reports_an_inconsistent_registry() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &Folder::new());
    fixture.task("web", "01-b", &Folder::new());
    let file = fixture.home.project_file("api");
    let api = fs::read_to_string(&file).unwrap();
    let problems = |board: &Board, project: usize| {
        let error = board.projects[project].error.clone().unwrap();
        assert_eq!(error.key, "registry-inconsistent");
        let home = fixture.home.root().display().to_string();
        for problem in &error.problems {
            assert!(problem.suggestion.as_ref().unwrap().contains(&home));
        }
        error
            .problems
            .into_iter()
            .map(|problem| (problem.config_key, problem.problem))
            .collect::<Vec<_>>()
    };

    let found = problems(&fixture.board(), 1);
    assert_eq!(found[0].0, "tasks");
    assert!(found[0].1.contains("01-a, 01-b"), "{found:?}");
    fs::write(&file, api.replace("\"API\"", "\"WEB\"")).unwrap();
    let found = problems(&fixture.board(), 0);
    assert_eq!(found[0].0, "prefix");
    assert!(found[0].1.contains("api, web"), "{found:?}");
    // Both problems of one project are listed.
    assert_eq!(problems(&fixture.board(), 1).len(), 2);
    // What is wrong in the configuration goes first.
    let broken = api
        .replace("\"API\"", "\"WEB\"")
        .replacen('{', "{\"acLimit\":0,", 1);
    fs::write(&file, broken).unwrap();
    let error = fixture.board().projects[0].error.clone().unwrap();
    assert_ne!(error.key, "registry-inconsistent");
    assert_eq!(error.problems.len(), 1, "{error:?}");
}

#[test]
fn shows_one_project_as_the_board_of_all_does() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &done());
    fixture.task("api", "01-b", &Folder::new());
    // What the other projects say about a project stays: a shared prefix, an unknown name.
    for (name, old, new) in [
        ("api", "\"API\"", "\"WEB\""),
        ("web", "[\"api\"]", "[\"api\",\"lama\"]"),
    ] {
        let file = fixture.home.project_file(name);
        let project = fs::read_to_string(&file).unwrap();
        assert!(project.contains(old));
        fs::write(&file, project.replace(old, new)).unwrap();
    }

    let mut all = fixture.board();
    let web = |name: &str| name == "web";
    let one = compute_shown(&fixture.home, at(NOW), Language::En, web).unwrap();

    all.projects.remove(0);
    assert!(all.projects[0].error.is_some() && !all.projects[0].warnings.is_empty());
    assert_eq!(one, all);
}

#[test]
fn goes_on_without_a_task_folder_list() {
    let fixture = Fixture::new();
    fs::write(fixture.home.tasks_folder("web"), "x").unwrap();
    let projects = fixture.board().projects;

    assert_eq!(projects[1].warnings[0].key, "tasks-unreadable");
    assert!(projects[1].tasks.is_empty());
}

#[test]
fn refuses_a_home_that_cannot_be_read() {
    let (_folder, home) = home();
    assert_eq!(compute(&home, at(NOW), Language::En).unwrap().projects, []);
    fs::write(home.root(), "").unwrap();

    assert!(compute(&home, at(NOW), Language::En).is_err());
}

#[test]
fn gives_the_same_bytes_every_time_and_writes_nothing() {
    let fixture = Fixture::new();
    for (name, files) in every_column() {
        fixture.task("web", name, &files);
    }
    let before = tree(fixture.folder.path());

    let boards: std::collections::BTreeSet<String> = (0..100)
        .map(|_| serde_json::to_string(&fixture.board()).unwrap())
        .collect();

    assert_eq!(boards.len(), 1);
    assert_eq!(tree(fixture.folder.path()), before);
    let board: Value = serde_json::from_str(boards.first().unwrap()).unwrap();
    assert_eq!(board["schemaVersion"], 1);
    assert_eq!(board["generatedAt"], "2026-12-04T12:00:00.000Z");
    assert_eq!(board["columns"][5], "Needs human");
    assert!(board["projects"][1]["tasks"][0]["timeLimit"].is_object());
}

fn web(fixture: &Fixture) -> crate::home::Project {
    fixture.home.project("web").unwrap()
}

fn issues(fixture: &Fixture, project: &crate::home::Project) -> KnownIssues {
    known_issues(&fixture.home, project, at(NOW), Language::En).unwrap()
}

// req: FR-BRD-020 AC 1
#[test]
fn lists_the_known_issues_of_related_projects() {
    let fixture = Fixture::new();
    fixture.task("api", "07-repair", &Folder::spec_approved());
    fixture.data("api", "07-repair", link("API-1", "fix"));
    fixture.task("api", "08-follow", &Folder::new());
    fixture.data("api", "08-follow", link("API-1", "follow-up"));
    // A repair that was cancelled is no issue any more.
    fixture.task("api", "05-dropped", &Folder::new().with("cancel.md", "x"));
    fixture.data("api", "05-dropped", link("API-1", "fix"));
    let waiting = Folder::new().visits(&[visit(1, "agent-question", None, "a", QUESTION)]);
    fixture.task("api", "09-waiting", &waiting);
    fixture.write("api", "06-broken", "plan.md", b"x");
    // A folder that is no task has no code to list.
    fixture.task("api", "not-a-task", &Folder::new());
    let before = tree(fixture.folder.path());

    let found = issues(&fixture, &web(&fixture));

    let listed: Vec<_> = found.projects[0]
        .issues
        .iter()
        .map(|issue| {
            (
                issue.code.as_str(),
                issue.project.as_str(),
                issue.title.as_str(),
                issue.stage,
                issue.reason.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            ("API-6", "api", "", "error", Some("task-unreadable")),
            ("API-7", "api", "Add a contact page", "needs-build", None),
            (
                "API-9",
                "api",
                "Add a contact page",
                "needs-human",
                Some("agent-question")
            ),
        ]
    );
    assert_eq!((found.projects[0].more, found.warnings.len()), (0, 0));
    assert_eq!(tree(fixture.folder.path()), before);
    for number in 10..31 {
        fixture.task("api", &format!("{number}-x"), &waiting);
    }
    let found = issues(&fixture, &web(&fixture));
    assert_eq!(found.projects[0].issues.len(), 20);
    assert_eq!(found.projects[0].more, 4);
    // The list is by project, whatever order the configuration names them in.
    let app = directory(fixture.folder.path(), "app");
    register(&fixture.home, "app", "APP", &app, json!({})).unwrap();
    fixture.task("app", "01-waiting", &waiting);
    let file = fixture.home.project_file("web");
    let related = fs::read_to_string(&file).unwrap();
    fs::write(&file, related.replace("[\"api\"]", "[\"app\",\"api\"]")).unwrap();
    let found = issues(&fixture, &web(&fixture));
    let projects: Vec<_> = found
        .projects
        .iter()
        .map(|project| project.issues[0].project.as_str())
        .collect();
    assert_eq!(projects, ["api", "app"]);
}

// req: FR-BRD-020 AC 2
#[test]
fn warns_about_a_related_project_that_is_not_registered() {
    let fixture = Fixture::new();
    let file = fixture.home.project_file("web");
    let project = fs::read_to_string(&file).unwrap();
    fs::write(&file, project.replace("[\"api\"]", "[\"lama\"]")).unwrap();

    let found = issues(&fixture, &web(&fixture));

    assert!(found.projects.is_empty());
    let detail = json!({"project": "lama"});
    assert_eq!(
        found.warnings,
        [Warning::new("related-project-unreadable", detail)]
    );
    // A project without issues has no list.
    fs::write(&file, project).unwrap();
    assert!(issues(&fixture, &web(&fixture)).projects.is_empty());
}

fn recent(fixture: &Fixture, summaries: &BTreeMap<String, Timestamp>) -> Vec<DoneTask> {
    recent_done(&fixture.home, "web", summaries, at(NOW), Language::En).unwrap()
}

fn codes(tasks: &[DoneTask]) -> Vec<&str> {
    tasks.iter().map(|task| task.code.as_str()).collect()
}

// req: FR-BRD-028 AC 1
#[test]
fn lists_the_five_newest_done_tasks() {
    let fixture = Fixture::new();
    let diff = "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n\
        diff --git \"a/b \\t\" \"b/b \\t\"\nnew file mode 100644\n\
        diff --git x y\n";
    for number in 1..=7 {
        let name = format!("{number:02}-a");
        let mut files = done().with("review/round-1/change.diff", diff);
        if number == 6 {
            files = files.with("cancel.md", "x");
        }
        fixture.task("web", &name, &files);
        // Task 2 is the newest by its first Done entry, then by number downwards.
        let hour = if number == 2 { 11 } else { number };
        let entries = [
            done_entry(&format!("{hour:02}:00:00")),
            done_entry("11:30:00"),
        ];
        fixture.history("web", &name, &entries);
    }
    let before = tree(fixture.folder.path());

    let found = recent(&fixture, &BTreeMap::new());

    assert_eq!(codes(&found), ["WEB-2", "WEB-7", "WEB-5", "WEB-4", "WEB-3"]);
    assert_eq!(found[0].files, ["src/a.rs", "b \\t"]);
    assert!(found[0].request.ends_with("02-a/request.md"));
    assert!(found[0].spec.ends_with("02-a/spec.md"));
    assert_eq!(tree(fixture.folder.path()), before);
}

// req: FR-BRD-028 AC 2
#[test]
fn takes_done_from_the_stage_and_not_from_the_ledger() {
    let fixture = Fixture::new();
    fixture.task("web", "09-reopened", &done().without("handover.md"));
    fixture.task("web", "10-untold", &done());
    fixture.task(
        "web",
        "11-dated",
        &done().without("review/round-1/change.diff"),
    );
    fixture.history("web", "11-dated", &[done_entry("09:00:00")]);
    fixture.task("web", "12-summed", &done());
    let time = Timestamp::from(at("10:00:00"));
    let later = Timestamp::from(at("11:00:00"));
    let summaries = BTreeMap::from([
        ("WEB-9".to_owned(), time),
        // Its history tells the time itself.
        ("WEB-11".to_owned(), later),
        ("WEB-12".to_owned(), time),
    ]);

    let found = recent(&fixture, &summaries);

    assert_eq!(codes(&found), ["WEB-12", "WEB-11", "WEB-10"]);
    assert!(found[1].files.is_empty());
    let missing = recent_done(&fixture.home, "none", &summaries, at(NOW), Language::En);
    assert_eq!(missing.unwrap(), []);
}

#[test]
fn names_the_reviewer_of_the_configuration() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &Folder::clean());
    let file = fixture.home.project_file("web");
    let project = fs::read_to_string(&file).unwrap();
    let reviewers = "\"checklists\":[\"code\"],\"reviewers\":{\"code\":{\"agent\":\"own-reviewer\"}},\"schemaVersion\"";
    fs::write(&file, project.replacen("\"schemaVersion\"", reviewers, 1)).unwrap();

    let review = fixture.found("WEB-1").review.unwrap();

    assert_eq!(review.scopes[0].reviewer, "own-reviewer");
    let others = reviewers
        .replace("{\"code\"", "{\"tests\"")
        .replace("[\"code\"]", "[\"code\",\"tests\"]");
    fs::write(&file, project.replacen("\"schemaVersion\"", &others, 1)).unwrap();
    let review = fixture.found("WEB-1").review.unwrap();
    assert_eq!(review.scopes[0].reviewer, "argani:reviewer");
}

#[test]
fn leaves_out_a_folder_that_is_gone() {
    let fixture = Fixture::new();
    let files = fixture.home.projects().unwrap();
    let folder = crate::home::TaskFolder {
        name: "01-gone".to_owned(),
        path: fixture.task_folder("web", "01-gone"),
        number: Some(1),
        slug: "gone".to_owned(),
    };

    let found = task::read(&fixture.home, &files[1], folder, at(NOW), Language::En);

    assert_eq!(found, None);
}

#[test]
fn stops_when_the_projects_cannot_be_listed() {
    let fixture = Fixture::new();
    let project = web(&fixture);
    let projects = fixture.home.projects_folder();
    fs::remove_dir_all(&projects).unwrap();
    fs::write(&projects, "x").unwrap();
    let (home, now) = (&fixture.home, at(NOW));

    assert!(compute(home, now, Language::En).is_err());
    assert!(known_issues(home, &project, now, Language::En).is_err());
    assert!(recent_done(home, "web", &BTreeMap::new(), now, Language::En).is_err());
}

fn set_mode(path: &std::path::Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

// Only Linux allows a name that is not UTF-8.
#[cfg(target_os = "linux")]
#[test]
fn keeps_a_task_folder_whose_name_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let fixture = Fixture::new();
    let name = std::ffi::OsStr::from_bytes(b"01-\xff");
    fs::create_dir_all(fixture.home.tasks_folder("web").join(name)).unwrap();

    let tasks = fixture.board().projects.remove(1).tasks;

    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].stage, "error");
}

#[test]
fn hides_nothing_in_a_folder_that_cannot_be_searched() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &Folder::new());
    for folder in [
        fixture.home.tasks_folder("web"),
        fixture.home.projects_folder(),
    ] {
        set_mode(&folder, 0o600);

        let projects = fixture.board().projects;

        set_mode(&folder, 0o700);
        assert_eq!(projects.len(), 2, "{folder:?}");
        if folder.ends_with("tasks") {
            assert_eq!(projects[1].tasks.len(), 1);
        }
    }
}

#[test]
fn adds_up_damaged_numbers_without_overflow() {
    let fixture = Fixture::new();
    let files = Folder::new()
        .with("review/round-4294967295/a.md", "x")
        .with("revisions/1/review/round-4294967295/a.md", "x");
    fixture.task("web", "01-a", &files);
    let mut entry = run(1, "ended", Some(u64::MAX));
    entry["durationMs"] = json!(u64::MAX);
    fixture.history("web", "01-a", &[entry.clone(), entry]);

    let metrics = fixture.found("WEB-1").metrics;

    assert_eq!(metrics.review_rounds, u32::MAX);
    assert_eq!(metrics.agent_milliseconds, u64::MAX);
    assert_eq!(metrics.tokens.map(|tokens| tokens.total), Some(u64::MAX));
}

#[test]
fn keeps_a_review_and_a_claim_when_the_configuration_cannot_be_read() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &Folder::clean());
    write_claim(&fixture, 1, &claim("11:59:59", &[]).to_string());
    fs::write(fixture.home.project_file("web"), "{").unwrap();

    let task = fixture.board().projects.remove(1).tasks.remove(0);

    assert!(task.claim.is_some());
    assert_eq!(task.warnings, []);

    write_claim(&fixture, 1, "{");
    let task = fixture.board().projects.remove(1).tasks.remove(0);
    assert_eq!(task.warnings[0].key, "task-data-invalid");
}

#[test]
fn warns_about_a_rating_file_that_cannot_be_read() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &Folder::new());
    let file = fixture.task_folder("web", "01-a").join("ratings.jsonl");
    fs::create_dir(&file).unwrap();

    let task = fixture.found("WEB-1");

    assert_eq!(task.rating, None);
    let detail = json!({"task": "WEB-1", "file": file});
    assert!(
        task.warnings
            .contains(&Warning::new("task-data-invalid", detail)),
        "{:?}",
        task.warnings
    );
}

#[test]
fn warns_about_a_related_project_whose_tasks_cannot_be_listed() {
    let fixture = Fixture::new();
    fixture.task("api", "09-a", &Folder::new());
    let tasks = fixture.home.tasks_folder("api");
    set_mode(&tasks, 0o000);

    let found = issues(&fixture, &web(&fixture));

    set_mode(&tasks, 0o700);
    assert!(found.projects.is_empty());
    let detail = json!({"project": "api"});
    assert_eq!(
        found.warnings,
        [Warning::new("related-project-unreadable", detail)]
    );
}

#[test]
fn gives_on_several_threads_what_one_thread_gives() {
    let run = |item: u32| item * 2;
    for count in [0, 1, 7, 8] {
        let items: Vec<u32> = (0..count).collect();
        let one_by_one: Vec<u32> = items.iter().map(|item| run(*item)).collect();
        for threads in [0, 1, 3, 8, 20] {
            let found = in_parallel(items.clone(), threads, run);
            assert_eq!(found, one_by_one, "{count} items on {threads} threads");
        }
    }
}

#[test]
fn names_a_broken_configuration_before_an_inconsistent_registry() {
    let fixture = Fixture::new();
    fixture.task("web", "01-a", &Folder::new());
    fixture.task("web", "01-b", &Folder::new());
    fs::write(fixture.home.project_file("web"), "{").unwrap();

    let web = fixture.board().projects.remove(1);

    assert_eq!(web.error.unwrap().key, "project-config-invalid");
}

#[test]
fn takes_folders_without_a_number_for_no_shared_number() {
    let fixture = Fixture::new();
    fixture.task("web", "notes", &Folder::new());
    fixture.task("web", "scratch", &Folder::new());

    let web = fixture.board().projects.remove(1);

    assert_eq!(web.tasks.len(), 2);
    assert_eq!(web.error, None);
}

#[test]
fn refuses_a_home_whose_path_is_no_text() {
    use std::os::unix::ffi::OsStrExt;

    let root = std::ffi::OsStr::from_bytes(b"/nowhere/\xff");
    let home = ArganiHome::locate(Some(root), None).unwrap();

    assert!(compute(&home, at(NOW), Language::En).is_err());
}

#[test]
fn writes_no_board_into_a_home_that_is_a_file() {
    let (_folder, home) = home();
    fs::write(home.root(), "x").unwrap();

    assert!(export(&home, &json!({})).is_err());
}

#[test]
#[should_panic(expected = "of one item")]
fn passes_on_the_panic_of_a_thread() {
    in_parallel(vec![1], 1, |_| -> u8 { panic!("of one item") });
}
