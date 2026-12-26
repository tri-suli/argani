//! `argani factory split`: splits a task.

use argani_core::actions::SplitReport;
use argani_core::checker::DEFAULT_CRITERIA_LIMIT;
use argani_core::factory::SessionId;
use argani_core::home::{Error, FoundTask, SplitReason, SplitTasks, TaskData};
use argani_messages::{Language, key, label};
use serde_json::{Value, json};

use crate::cli::agent_input;
use crate::cli::answer::Answer;
use crate::cli::call::Call;
use crate::cli::refusal::Refused;
use crate::cli::result::{ResultKind, Role};
use crate::cli::write::write;

pub fn run(call: &Call, task: &FoundTask, session: &str, input: &str) -> Answer {
    let Some(report) = agent_input::split(input) else {
        return call.usage();
    };
    let refused = Refused {
        action: &call.name,
        command: &format!("argani factory split {}", task.code),
    };
    let id = SessionId::parse(session);
    write(
        call,
        task,
        Some(session),
        &refused,
        |actions| match actions.split_task(task, id.as_ref(), &report) {
            Ok(created) => Ok(Ok(created)),
            // A report that names its parts wrongly is bad input.
            Err(argani_core::actions::Error::Home(
                Error::SplitReportInvalid { .. } | Error::SplitSlugShared { .. },
            )) => Ok(Err(())),
            Err(error) => Err(error),
        },
        |created| match created {
            Ok(created) => split(call, task, &report, &created),
            Err(()) => call.usage(),
        },
    )
}

fn split(call: &Call, task: &FoundTask, report: &SplitReport, created: &SplitTasks) -> Answer {
    let language = call.language;
    let project = call.home.project(&task.project).ok();
    let limit = project
        .and_then(|project| project.setting("acLimit")?.as_u64())
        .unwrap_or(DEFAULT_CRITERIA_LIMIT.into())
        .to_string();
    let code = task.code.to_string();
    let mut answer = Answer::new(ResultKind::Ok);
    if created.tasks.is_empty() && report.cannot_split.is_some() {
        // shortcut: the claim is not released, which FR-FAC-010 asks for; release phase 4.
        let count = report.criteria_count.unwrap_or_default().to_string();
        let values = [
            ("task", code.as_str()),
            ("count", &count),
            ("limit", &limit),
        ];
        answer = Answer::report(language, key::AC_LIMIT_EXCEEDED, Role::Cause, &values);
    }
    let mut listed = Vec::new();
    for part in &created.tasks {
        let data = TaskData::read(&part.folder, &part.code).ok();
        let reason = data.as_ref().and_then(|data| data.split_reason);
        let after = data.map(|data| data.after).unwrap_or_default();
        add_line(&mut answer, language, &code, part, reason, &after, &limit);
        listed.push(json!({
            "task": part.code.to_string(),
            "title": part.title,
            "reason": reason,
            "after": after,
        }));
    }
    if created.skipped_lines > 0 {
        let count = created.skipped_lines.to_string();
        let file = task.folder.join("history.jsonl").display().to_string();
        let values = [("count", count.as_str()), ("file", &file)];
        answer.add(language, key::DATA_LINE_SKIPPED, &values);
    }
    answer.data.insert("tasks".to_owned(), Value::Array(listed));
    answer
}

/// The `task-split` line of one part.
fn add_line(
    answer: &mut Answer,
    language: Language,
    origin: &str,
    part: &FoundTask,
    reason: Option<SplitReason>,
    after: &[String],
    limit: &str,
) {
    let text =
        |label_key, values: &[(&str, &str)]| label(language, label_key, values).unwrap_or_default();
    let reason = match reason {
        Some(SplitReason::AcLimit) => text(key::TASK_SPLIT_REASON_AC_LIMIT, &[("limit", limit)]),
        Some(SplitReason::SeparateDeliverables) => {
            text(key::TASK_SPLIT_REASON_SEPARATE_RESULTS, &[])
        }
        Some(SplitReason::IndependentAreas) => text(key::TASK_SPLIT_REASON_INDEPENDENT_AREAS, &[]),
        None => String::new(),
    };
    let order = match after {
        [] => String::new(),
        codes => text(
            key::TASK_SPLIT_ORDER_AFTER,
            &[("previous", &codes.join(", "))],
        ),
    };
    let new = part.code.to_string();
    let values = [
        ("newTask", new.as_str()),
        ("title", &part.title),
        ("task", origin),
        ("reason", &reason),
        ("order", &order),
    ];
    answer.add(language, key::TASK_SPLIT, &values);
}
